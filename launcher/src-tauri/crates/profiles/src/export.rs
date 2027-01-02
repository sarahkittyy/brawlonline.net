//! A profile written as a file ([`crate::shared`]): only what is on in it. What has a link is that link; the rest are the
//! player's own files, which are left out or make it a zip.

use crate::choices::Choices;
use crate::shared::{has_link, Origin, Shared, SharedArt, SharedPack, SharedSkin, SharedSong, SharedStage, FILE, FORMAT, VERSION};
use crate::zip::Writer;
use ppo_music::setup::Music;
use ppo_skins::hd_textures::HD_PACKS;
use ppo_skins::library::choices::SkinChoice;
use ppo_skins::library::LibrarySkin;
use ppo_skins::texture_packs::{self, PackId};
use ppo_skins::texture_skins;
use ppo_stages::art::ArtFrom;
use ppo_stages::setup::Stages;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The parts of the Skins page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Parts {
    pub skins: bool,
    pub textures: bool,
    pub stages: bool,
    pub music: bool,
}

/// What a part has: how many, and how many of them are files of the player's own, of how many bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Count {
    pub count: usize,
    pub own: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct About {
    pub skins: Count,
    pub textures: Count,
    pub stages: Count,
    pub music: Count,
}

/// A file of the player's own for the zip.
enum Own {
    At(String, PathBuf),
    Bytes(String, Vec<u8>),
}

/// The libraries a profile is made of.
pub struct From<'a> {
    pub skins: Vec<SkinFiles>,
    pub user: String,
    pub stages: &'a Stages,
    pub music: &'a Music,
}

/// The ending of a song's file: it is kept without one.
fn song_ending(bytes: &[u8]) -> &'static str {
    match bytes {
        [b'R', b'S', b'T', b'M', ..] => "brstm",
        [b'R', b'I', b'F', b'F', ..] => "wav",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [b'f', b'L', b'a', b'C', ..] => "flac",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "m4a",
        _ => "mp3",
    }
}

fn pack_dir(user: &str, id: &PackId) -> Option<PathBuf> {
    texture_packs::list(user, true).into_iter().find(|p| p.folder == id.folder && p.name == id.name).map(|p| PathBuf::from(p.path))
}

/// What [`collect`] found: the profile, its own files and the counts.
struct Collected {
    shared: Shared,
    own: Vec<Own>,
    about: About,
}

/// A skin, its file, and the pictures the player gave it by their kind.
pub type SkinFiles = (LibrarySkin, PathBuf, Vec<(String, PathBuf)>);

/// (As the library finds it: `Library::find`.)
fn find<'a>(skins: &'a [SkinFiles], c: &SkinChoice) -> Option<&'a SkinFiles> {
    let same_file = |s: &&SkinFiles| c.file_sha256.is_some() && s.0.file_sha256 == c.file_sha256;
    let was = |s: &&SkinFiles| s.0.was.contains(&c.sha256);
    skins.iter().find(|s| s.0.sha256 == c.sha256).or_else(|| skins.iter().find(was)).or_else(|| skins.iter().find(same_file))
}

fn size(path: &Path) -> u64 {
    ppo_common::fs_stat::metadata(path).map_or(0, |m| m.len())
}

/// `files`: with the player's own files; without, those are left out.
fn collect(name: &str, choices: &Choices, from: &From, parts: Parts, files: bool) -> Result<Collected, String> {
    let mut out = Shared { format: FORMAT.into(), v: VERSION, name: name.into(), ..Shared::default() };
    let mut own: Vec<Own> = Vec::new();
    let mut about = About::default();

    for c in choices.skins.iter().filter(|c| parts.skins && c.on()) {
        let Some((skin, pac, pictures)) = find(&from.skins, c) else { continue };
        let link = has_link(&skin.source);
        about.skins.count += 1;
        let no = out.skins.len();
        let mut one = SharedSkin {
            from: Origin { name: skin.name.clone(), author: skin.author.clone(), source: link.then(|| skin.source.clone()), data: None },
            choice: c.clone(),
            path: skin.origin.clone(),
            ..SharedSkin::default()
        };
        let sharp = if link { Vec::new() } else { texture_skins::sharp_of(&from.user, &skin.sha256) };
        if !link {
            about.skins.own += 1;
            about.skins.bytes += size(pac) + sharp.iter().map(|f| f.2).sum::<u64>();
        }
        about.skins.bytes += pictures.iter().map(|p| size(&p.1)).sum::<u64>();
        if files {
            if !link {
                let at = format!("skins/{no}.pac");
                own.push(Own::At(at.clone(), pac.clone()));
                one.from.data = Some(at);
            }
            if !sharp.is_empty() {
                let dir = format!("skins/{no}/");
                own.extend(sharp.into_iter().map(|(name, path, _)| Own::At(format!("{dir}{name}"), path)));
                one.sharp = Some(dir);
            }
            for (kind, path) in pictures {
                let at = format!("skins/{no}-{kind}.png");
                own.push(Own::At(at.clone(), path.clone()));
                one.pictures.insert(kind.clone(), at);
            }
        } else if !link {
            continue;
        }
        out.skins.push(one);
    }

    for id in choices.textures.iter().filter(|_| parts.textures) {
        if let Some(pack) = HD_PACKS.iter().find(|p| p.id() == *id) {
            about.textures.count += 1;
            out.textures.push(SharedPack { hd: true, build: pack.build.into(), ..SharedPack::default() });
            continue;
        }
        let Some(dir) = pack_dir(&from.user, id) else { continue };
        about.textures.count += 1;
        let (source, author) = texture_packs::source_of(&dir);
        let source = source.filter(has_link);
        let link = source.is_some();
        let mut one = SharedPack { from: Origin { name: id.name.clone(), author, source, data: None }, build: SharedPack::build_of(&id.folder), hd: false };
        if !link {
            let all = texture_packs::files_of(&dir);
            about.textures.own += 1;
            about.textures.bytes += all.iter().map(|f| f.2).sum::<u64>();
            if !files {
                continue;
            }
            let at = format!("textures/{}/", out.textures.len());
            own.extend(all.into_iter().map(|(path, rel, _)| Own::At(format!("{at}{}", rel.replace('\\', "/")), path)));
            one.from.data = Some(at);
        }
        out.textures.push(one);
    }

    if parts.stages {
        let lib = from.stages.read();
        let mut kept = BTreeSet::new();
        for sha in choices.stages.stages() {
            let Some(s) = lib.get(sha) else { continue };
            about.stages.count += 1;
            let link = has_link(&s.source);
            let mut one = SharedStage {
                from: Origin { name: s.name.clone(), author: s.author.clone(), source: link.then(|| s.source.clone()), data: None },
                sha256: s.sha256.clone(),
                file: s.file.clone(),
                picture: s.picture.clone(),
            };
            if !link {
                let path = lib.path(sha);
                about.stages.own += 1;
                about.stages.bytes += size(&path);
                if !files {
                    continue;
                }
                let at = format!("stages/{}.pac", out.stages.list.len());
                own.push(Own::At(at.clone(), path));
                one.from.data = Some(at);
            }
            kept.insert(sha.to_owned());
            out.stages.list.push(one);
        }
        out.stages.on = choices.stages.on.clone();
        out.stages.on.values_mut().for_each(|on| on.retain(|_, sha| kept.contains(sha)));
        out.stages.on.retain(|_, on| !on.is_empty());
        for (of, chosen) in choices.stages.art.iter().filter(|(of, _)| of.contains('.') || kept.contains(*of)) {
            let mut one = SharedArt { from: chosen.from, files: None };
            if chosen.from == ArtFrom::Own {
                let Some(pictures) = lib.own_art(of, chosen) else { continue };
                about.stages.bytes += pictures.iter().map(|p| p.len() as u64).sum::<u64>();
                if !files {
                    continue;
                }
                let no = out.stages.art.len();
                let names = [format!("stages/art-{no}-icon.png"), format!("stages/art-{no}-wide.png")];
                own.extend(names.iter().cloned().zip(pictures).map(|(n, p)| Own::Bytes(n, p)));
                one.files = Some(names);
            }
            out.stages.art.insert(of.clone(), one);
        }
    }

    if parts.music {
        let lib = from.music.read();
        let music = from.music.whole(&choices.music);
        let mut used: BTreeSet<String> = music.games.values().flat_map(|m| m.songs(&lib)).collect();
        used.retain(|id| !choices.music.songs_off.contains(id));
        for id in &used {
            let Some(s) = lib.get(id) else { continue };
            about.music.count += 1;
            let mut one = SharedSong {
                from: Origin { name: s.name.clone(), author: Some(s.author.clone()).filter(|a| !a.is_empty()), source: None, data: None },
                id: s.id.clone(),
                page: s.page.clone(),
                looped: s.looped,
                volume: s.volume,
                last_stock: None,
            };
            let link = one.sound().is_some();
            if !link || s.last_stock.is_some() {
                let got = from.music.files_of(id)?;
                let bytes = if link { 0 } else { got.source.len() as u64 } + got.last_stock.as_ref().map_or(0, |b| b.len() as u64);
                about.music.own += usize::from(!link);
                about.music.bytes += bytes;
                if files {
                    if !link {
                        let at = format!("music/{id}.{}", song_ending(&got.source));
                        own.push(Own::Bytes(at.clone(), got.source));
                        one.from.data = Some(at);
                    }
                    if let Some(last) = got.last_stock {
                        let at = format!("music/{id}-last-stock.brstm");
                        own.push(Own::Bytes(at.clone(), last));
                        one.last_stock = Some(at);
                    }
                } else if !link {
                    continue;
                }
            }
            out.music.songs.push(one);
        }
        let lists: BTreeSet<&String> = music.games.values().flat_map(|m| m.lists.values()).flat_map(|c| &c.playlists).collect();
        out.music.playlists = lib.playlists().iter().filter(|p| lists.contains(&p.id)).cloned().collect();
        let there: BTreeSet<&String> = out.music.songs.iter().map(|s| &s.id).collect();
        for p in &mut out.music.playlists {
            p.songs.retain(|s| ppo_music::library::is_built_in(s) || there.contains(s));
        }
        let songs = out.music.songs.iter().map(|s| (s.id.clone(), s.id.clone())).collect();
        let playlists = out.music.playlists.iter().map(|p| (p.id.clone(), p.id.clone())).collect();
        out.music.games = music.games.iter().map(|(g, m)| (g.clone(), m.renamed(&songs, &playlists))).collect();
        out.music.games.retain(|_, m| !m.lists.is_empty() || !m.everywhere.is_empty());
    }
    Ok(Collected { shared: out, own, about })
}

/// What an export of the profile has.
pub fn about(choices: &Choices, from: &From) -> Result<About, String> {
    Ok(collect("", choices, from, Parts { skins: true, textures: true, stages: true, music: true }, false)?.about)
}

/// Writes the profile to `to`: a zip with the player's own files when `files`, else a JSON file.
pub fn write(name: &str, choices: &Choices, from: &From, parts: Parts, files: bool, to: &Path) -> Result<(), String> {
    let Collected { shared, own, .. } = collect(name, choices, from, parts, files)?;
    let json = serde_json::to_vec_pretty(&shared).map_err(|e| e.to_string())?;
    // (Whole, or not at all: an export that fails leaves the file that was there.)
    let part = to.with_extension("part");
    let made = (|| {
        if !files {
            return std::fs::write(&part, &json).map_err(|e| format!("{}: {e}", to.display()));
        }
        let mut zip = Writer::create(&part)?;
        zip.add(FILE, &json)?;
        for f in own {
            match f {
                Own::At(name, path) => zip.add(&name, &std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)?,
                Own::Bytes(name, bytes) => zip.add(&name, &bytes)?,
            }
        }
        zip.finish()
    })();
    let made = made.and_then(|()| std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display())));
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}
