//! Skins online (docs/design/skins-sync.md): the costume files players share with the other players
//! of their matches. accounts stores them (`accounts::skins`), each account names at most
//! [`MAX_SHARED`] of them (`account_skins`, migrations/0066_skins.sql), and mm passes a match's
//! players the shared skins of each other player for the match's build ([`Player::skins`]).
//!
//! [`Player::skins`]: crate::proto::Player::skins

use serde::{Deserialize, Serialize};

/// Shared skins per account.
pub const MAX_SHARED: usize = 5;
/// Masquerade's cosmetic ids are below this.
pub const MAX_FIGHTER: u8 = 127;
/// Masquerade has up to 50 CSS slots per fighter.
pub const MAX_SLOT: u8 = 49;

/// One shared skin as a match's players get it: the file (its SHA-256, lowercase hex, and size),
/// the fighter (Masquerade's cosmetic id) and the stock CSS slot it stands in for, which every
/// machine plays when the skin is not used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSkin {
    pub sha256: String,
    pub fighter: u8,
    pub base_slot: u8,
    pub size: u32,
}

/// One of an account's shared skins with the build it is for (mm's id of a mod, empty for P+, as
/// `ratings.game` and match records keep it): the account lookup's `shared_skins`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSkin {
    pub sha256: String,
    #[serde(default)]
    pub game: String,
    pub fighter: u8,
    pub base_slot: u8,
    pub size: u32,
}

/// The skins of `skins` for the build `game`, in their order, at most [`MAX_SHARED`].
pub fn for_game(skins: &[AccountSkin], game: &str) -> Vec<SharedSkin> {
    skins
        .iter()
        .filter(|s| s.game == game)
        .take(MAX_SHARED)
        .map(|s| SharedSkin { sha256: s.sha256.clone(), fighter: s.fighter, base_slot: s.base_slot, size: s.size })
        .collect()
}

/// 64 lowercase hex digits.
pub fn valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skin(n: u8, game: &str) -> AccountSkin {
        AccountSkin {
            sha256: format!("{:064x}", n),
            game: game.into(),
            fighter: n,
            base_slot: 0,
            size: 1000 + n as u32,
        }
    }

    #[test]
    fn a_builds_skins_in_order() {
        let all = vec![skin(1, ""), skin(2, "cobalt"), skin(3, ""), skin(4, "")];
        let pplus = for_game(&all, "");
        assert_eq!(pplus.iter().map(|s| s.fighter).collect::<Vec<_>>(), vec![1, 3, 4]);
        assert_eq!(pplus[0].size, 1001);
        assert_eq!(for_game(&all, "cobalt").len(), 1);
        assert!(for_game(&all, "rex").is_empty());
        let many: Vec<_> = (0..9).map(|n| skin(n, "")).collect();
        assert_eq!(for_game(&many, "").len(), MAX_SHARED);
    }

    #[test]
    fn hashes_are_lowercase_hex() {
        assert!(valid_sha256(&"a".repeat(64)));
        assert!(!valid_sha256(&"A".repeat(64)));
        assert!(!valid_sha256(&"a".repeat(63)));
        assert!(!valid_sha256(&"g".repeat(64)));
    }

    #[test]
    fn the_wire_form_is_camel_case() {
        let s = SharedSkin { sha256: "ab".into(), fighter: 2, base_slot: 3, size: 4 };
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"sha256":"ab","fighter":2,"baseSlot":3,"size":4}"#);
        let a: AccountSkin = serde_json::from_str(r#"{"sha256":"ab","fighter":2,"baseSlot":3,"size":4}"#).unwrap();
        assert_eq!(a.game, "");
    }
}
