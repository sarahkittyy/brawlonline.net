//! The owner's side (docs/design/skins-sync.md §3): which library skins this player offers, and
//! keeping the server's shared list (and files) the same as that.

use super::{server_game, LibrarySkin, ServerError, SharedSkin, SkinServer, SkinSource, MAX_SHARED};

/// What `build` offers: its enabled library skins that pass `passes` (the server's checks and the
/// same skeleton as their base slot on this card: a skin that would fall back everywhere is not
/// offered), the newest first, at most [`MAX_SHARED`].
pub fn to_share(library: &dyn SkinSource, build: &str, passes: impl Fn(&LibrarySkin) -> bool) -> Vec<LibrarySkin> {
    let mut skins: Vec<LibrarySkin> = library.enabled(build).into_iter().filter(|s| s.enabled).collect();
    skins.sort_by(|a, b| b.added_at.cmp(&a.added_at).then_with(|| a.sha256.cmp(&b.sha256)));
    skins.dedup_by(|a, b| a.sha256 == b.sha256);
    skins.into_iter().filter(|s| passes(s)).take(MAX_SHARED).collect()
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncOutcome {
    /// Files sent to the server.
    pub uploaded: Vec<String>,
    /// Files the server would not take (its checks, or taken down): left out of the list.
    pub refused: Vec<(String, String)>,
    /// The list was replaced.
    pub listed: bool,
}

/// Makes the account's shared list hold `skins` for `build` (its other builds' entries after them,
/// as many as fit in [`MAX_SHARED`]): uploads each file the server's list does not name yet, then
/// sets the list when it differs. `read`: a library skin's bytes.
pub async fn sync_shared(server: &dyn SkinServer, build: &str, skins: &[LibrarySkin], read: impl Fn(&LibrarySkin) -> Option<Vec<u8>>) -> Result<SyncOutcome, ServerError> {
    let game = server_game(build).to_owned();
    let current = server.shared().await?;
    let mut out = SyncOutcome::default();
    let mut mine: Vec<(String, SharedSkin)> = Vec::new();
    for skin in skins {
        let listed = current.iter().any(|(_, s)| s.sha256 == skin.sha256);
        if !listed {
            let Some(bytes) = read(skin) else { continue };
            match server.upload(&skin.sha256, bytes).await {
                Ok(()) => out.uploaded.push(skin.sha256.clone()),
                Err(ServerError::Refused(why)) => {
                    out.refused.push((skin.sha256.clone(), why));
                    continue;
                }
                Err(ServerError::Removed) => {
                    out.refused.push((skin.sha256.clone(), "taken down".into()));
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        mine.push((game.clone(), skin.shared()));
    }
    let others = current.iter().filter(|(g, _)| g != &game).cloned();
    let want: Vec<(String, SharedSkin)> = mine.into_iter().chain(others).take(MAX_SHARED).collect();
    let same = |a: &[(String, SharedSkin)], b: &[(String, SharedSkin)]| {
        a.len() == b.len() && a.iter().zip(b).all(|((ga, sa), (gb, sb))| ga == gb && sa.sha256 == sb.sha256 && sa.fighter == sb.fighter && sa.base_slot == sb.base_slot)
    };
    if !same(&want, &current) {
        server.set_shared(want).await?;
        out.listed = true;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::check::tests::skin_file;
    use crate::sync::sha256_hex;
    use crate::sync::testing::FakeServer;
    use std::collections::HashMap;

    struct Lib(Vec<LibrarySkin>);

    impl SkinSource for Lib {
        fn enabled(&self, build: &str) -> Vec<LibrarySkin> {
            self.0.iter().filter(|s| s.build == build && s.enabled).cloned().collect()
        }
        fn skin_for_slot(&self, build: &str, fighter: u8, css_slot: u8) -> Option<LibrarySkin> {
            self.0.iter().find(|s| s.build == build && s.fighter == fighter && s.slot == Some(css_slot)).cloned()
        }
    }

    fn entry(file: &[u8], added_at: u64, enabled: bool) -> LibrarySkin {
        LibrarySkin {
            sha256: sha256_hex(file),
            size: file.len() as u64,
            build: "pplus".into(),
            fighter: 0,
            kind: 0,
            base_slot: 0,
            slot: Some(20 + added_at as u8),
            file_no: None,
            enabled,
            name: String::new(),
            source: Default::default(),
            added_at,
        }
    }

    #[test]
    fn offers_the_five_newest_enabled_skins_that_pass() {
        let files: Vec<Vec<u8>> = (0..8).map(|i| skin_file(0, i)).collect();
        let mut lib: Vec<LibrarySkin> = files.iter().enumerate().map(|(i, f)| entry(f, i as u64, true)).collect();
        lib[7].enabled = false;
        let bad = lib[6].sha256.clone();
        let picked = to_share(&Lib(lib), "pplus", |s| s.sha256 != bad);
        assert_eq!(picked.iter().map(|s| s.added_at).collect::<Vec<_>>(), [5, 4, 3, 2, 1]);
        assert!(to_share(&Lib(vec![]), "pplus", |_| true).is_empty());
    }

    #[tokio::test]
    async fn uploads_what_the_server_lacks_and_sets_the_list_once() {
        let server = FakeServer::default();
        let files: HashMap<String, Vec<u8>> = (0..2).map(|i| skin_file(0, i)).map(|f| (sha256_hex(&f), f)).collect();
        let skins: Vec<LibrarySkin> = files.values().enumerate().map(|(i, f)| entry(f, i as u64, true)).collect();
        // Another build's skin stays after these.
        let other = skin_file(1, 9);
        server.files.lock().unwrap().insert(sha256_hex(&other), other.clone());
        let other_skin = SharedSkin { sha256: sha256_hex(&other), fighter: 0, base_slot: 1, size: other.len() as u64 };
        server.shared.lock().unwrap().push(("cobalt".into(), other_skin.clone()));

        let read = |s: &LibrarySkin| files.get(&s.sha256).cloned();
        let first = sync_shared(&server, "pplus", &skins, read).await.unwrap();
        assert_eq!(first.uploaded.len(), 2);
        assert!(first.listed);
        let list = server.shared.lock().unwrap().clone();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].0, "");
        assert_eq!(list[2], ("cobalt".into(), other_skin));

        // Again: nothing to upload, nothing to set.
        let again = sync_shared(&server, "pplus", &skins, read).await.unwrap();
        assert_eq!(again, SyncOutcome::default());
        assert_eq!(server.uploads.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_file_the_server_refuses_is_left_out() {
        let server = FakeServer::default();
        let file = skin_file(0, 1);
        let skin = entry(&file, 1, true);
        // The library's bytes are not the key's (a changed file): the server refuses them.
        let out = sync_shared(&server, "pplus", std::slice::from_ref(&skin), |_| Some(skin_file(0, 2))).await.unwrap();
        assert_eq!(out.refused.len(), 1);
        assert!(!out.listed);
        assert!(server.shared.lock().unwrap().is_empty());
    }
}
