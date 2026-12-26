//! `bo-player.bin`: the account a Wii plays as, as its app writes it after a sign-in (wii/app/signin_core.h
//! `readUser`, `encodeProfile`). It holds the play key, as the launcher's user.json does.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const SIZE: usize = 440;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The card's codes as the app names them (`gameKeyFor`): its loader and Project+'s four code files.
pub fn game_key(root: &Path) -> Result<String, String> {
    let digest = |path: &str| -> Result<Option<String>, String> {
        match std::fs::read(root.join(path)) {
            Ok(data) => Ok(Some(hex(&Sha256::digest(data)))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    };
    let boot = match digest("apps/brawl-wii-check/loader.dol")? {
        Some(own) => own,
        None => digest("apps/project+/boot.dol")?.ok_or("The card has no Project+ loader")?,
    };
    let mut text = format!("boot={boot}\n");
    for name in ["NETPLAY.GCT", "NETBOOST.GCT", "RSBE01.GCT", "BOOST.GCT"] {
        text += &format!("{name}={}\n", digest(&format!("Project+/{name}"))?.unwrap_or("-".into()));
    }
    Ok(format!("Project+:{}", &hex(&Sha256::digest(text))[..32]))
}

/// [A-Z]{2,4}#[1-9][0-9]{0,3}
fn is_code(code: &str) -> bool {
    let Some((name, number)) = code.split_once('#') else { return false };
    (2..=4).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_uppercase())
        && (1..=4).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
        && !number.starts_with('0')
}

/// The file for `user` (user.json); None when the app would refuse it too: then the player logs in on the Wii.
pub fn encode(user: &Value, game: &str) -> Option<Vec<u8>> {
    let text = |key: &str| user.get(key)?.as_str().filter(|s| !s.is_empty());
    let (uid, key, code, name) = (text("uid")?, text("playKey")?, text("connectCode")?, text("displayName")?);
    let plain = |s: &str| s.bytes().all(|b| (33..=126).contains(&b));
    let shown = !name.trim_matches(' ').is_empty() && name.bytes().all(|b| b >= 32 && b != 127);
    if !plain(uid) || !plain(key) || !is_code(code) || !shown || game.len() != 41 {
        return None;
    }
    let mut out = b"BWA1".to_vec();
    for (field, size) in [(uid, 64), (key, 256), (code, 9), (name, 61), (game, 42)] {
        // (With the zero that ends it.)
        if field.len() >= size {
            return None;
        }
        out.extend(field.bytes().chain(std::iter::repeat(0)).take(size));
    }
    out.extend(crc32fast::hash(&out).to_be_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_profile_is_as_the_app_writes_it() {
        let user = json!({ "uid": "u1", "playKey": "k".repeat(43), "connectCode": "WEND#123", "displayName": "Wendy é" });
        let game = format!("Project+:{}", "0".repeat(32));
        let out = encode(&user, &game).unwrap();
        assert_eq!(out.len(), SIZE);
        assert_eq!((&out[..6], out[6], &out[68..71], &out[324..332]), (&b"BWA1u1"[..], 0, &b"kkk"[..], &b"WEND#123"[..]));
        assert_eq!((&out[333..341], &out[394..435], out[435]), ("Wendy é".as_bytes(), game.as_bytes(), 0));
        assert_eq!(out[436..], crc32fast::hash(&out[..436]).to_be_bytes());
        for (key, bad) in [("connectCode", "wend#1"), ("connectCode", "WEND#0"), ("displayName", "  "), ("playKey", "a b"), ("uid", "")] {
            let mut user = user.clone();
            user[key] = bad.into();
            assert_eq!(encode(&user, &game), None, "{key} {bad}");
        }
        let mut long = user.clone();
        long["playKey"] = "k".repeat(256).into();
        assert_eq!(encode(&long, &game), None);
    }
}
