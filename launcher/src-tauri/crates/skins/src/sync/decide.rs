//! The two rules every machine of a match must apply alike (docs/design/skins-sync.md §1, §3), as pure
//! functions. The core (GameplaySession's setup) applies the same rules; these are the reference the
//! launcher and its tests use.

use super::SharedSkin;
use std::collections::HashSet;

/// One port's lock-in as far as skins go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub fighter: u8,
    /// The costume the lock-in carries: the base slot when it names a skin.
    pub costume: u8,
    /// The lock-in's `sk`.
    pub skin: Option<String>,
    /// The machine this port plays on.
    pub machine: usize,
}

/// The host's setup rule: port P plays its lock-in's skin only when (1) the skin is on P's player's
/// shared list from match found, for that fighter and with that base slot as the costume, and
/// (2) every other machine of the session said (`skr`) it has the file, checked. Otherwise none: the
/// port plays its costume, the base slot.
///
/// `shared[p]`: port p's player's skins from match found. `ready[m]`: machine m's `skr`.
pub fn setup_skins(picks: &[Pick], shared: &[Vec<SharedSkin>], ready: &[HashSet<String>]) -> Vec<Option<String>> {
    picks
        .iter()
        .enumerate()
        .map(|(p, pick)| {
            let sha = pick.skin.as_ref()?;
            let listed = shared.get(p)?.iter().any(|s| &s.sha256 == sha && s.fighter == pick.fighter && s.base_slot == pick.costume);
            let everyone = ready.iter().enumerate().all(|(m, has)| m == pick.machine || has.contains(sha));
            (listed && everyone).then(|| sha.clone())
        })
        .collect()
}

/// The clash rule of repeats (2026-12-11, 95cd34658 and 4b9a32e56, unchanged): nobody's costume is
/// changed; a port whose fighter, costume and skin (or none) are all those of an earlier port is
/// shaded, one step per earlier repeat. `skins` is the setup's (after [`setup_skins`]), so a skin that
/// fell back is a plain base slot here. 0 = not shaded.
pub fn shades(picks: &[Pick], skins: &[Option<String>]) -> Vec<u8> {
    let key = |p: usize| (picks[p].fighter, picks[p].costume, skins.get(p).cloned().flatten());
    (0..picks.len()).map(|p| (0..p).filter(|&q| key(q) == key(p)).count() as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(fighter: u8, costume: u8, skin: Option<&str>, machine: usize) -> Pick {
        Pick { fighter, costume, skin: skin.map(str::to_owned), machine }
    }

    fn skin(sha: &str, fighter: u8, base_slot: u8) -> SharedSkin {
        SharedSkin { sha256: sha.into(), fighter, base_slot, size: 1 }
    }

    fn set(keys: &[&str]) -> HashSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn a_skin_plays_only_when_every_other_machine_has_it() {
        let picks = [pick(0x25, 3, Some("a"), 0), pick(0x13, 0, None, 1)];
        let shared = [vec![skin("a", 0x25, 3)], vec![]];
        assert_eq!(setup_skins(&picks, &shared, &[set(&[]), set(&["a"])]), [Some("a".into()), None]);
        // The other machine lacks it (late, refused, or the switch off there): the base slot for all.
        assert_eq!(setup_skins(&picks, &shared, &[set(&["a"]), set(&[])]), [None, None]);
        // 2v2: every other machine, not only one.
        let picks4 = [pick(0x25, 3, Some("a"), 0), pick(0, 0, None, 1), pick(0, 1, None, 2), pick(0, 2, None, 3)];
        let shared4 = [vec![skin("a", 0x25, 3)], vec![], vec![], vec![]];
        assert_eq!(setup_skins(&picks4, &shared4, &[set(&[]), set(&["a"]), set(&["a"]), set(&[])])[0], None);
        assert_eq!(setup_skins(&picks4, &shared4, &[set(&[]), set(&["a"]), set(&["a"]), set(&["a"])])[0], Some("a".into()));
    }

    #[test]
    fn a_skin_not_on_the_players_list_for_that_fighter_and_slot_never_plays() {
        let ready = [set(&[]), set(&["a"])];
        let shared = [vec![skin("a", 0x25, 3)], vec![]];
        for p in [pick(0x25, 3, Some("b"), 0), pick(0x13, 3, Some("a"), 0), pick(0x25, 4, Some("a"), 0)] {
            assert_eq!(setup_skins(&[p, pick(0, 0, None, 1)], &shared, &ready), [None, None]);
        }
    }

    #[test]
    fn repeats_are_shaded_by_fighter_costume_and_skin() {
        // Same fighter and costume, one with a shown skin: no clash.
        let picks = [pick(0x25, 3, Some("a"), 0), pick(0x25, 3, None, 1)];
        assert_eq!(shades(&picks, &[Some("a".into()), None]), [0, 0]);
        // The skin fell back to its base slot, the other's pick: the later port is shaded.
        assert_eq!(shades(&picks, &[None, None]), [0, 1]);
        // The same skin twice: shaded like any repeat.
        let both = [pick(0x25, 3, Some("a"), 0), pick(0x25, 3, Some("a"), 1)];
        assert_eq!(shades(&both, &[Some("a".into()), Some("a".into())]), [0, 1]);
        let three = [pick(0, 0, None, 0), pick(0, 0, None, 1), pick(0, 1, None, 2), pick(0, 0, None, 3)];
        assert_eq!(shades(&three, &[None, None, None, None]), [0, 1, 0, 2]);
    }
}
