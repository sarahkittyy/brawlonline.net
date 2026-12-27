//! Signing a Wii in with a code (docs/wii.md, "Signing in"): the console shows 6 digits and a QR code, its player
//! enters them at `/wii/signin/` on a phone or PC where they log in, and the console gets their profile. The password
//! is never typed on the Wii and never reaches it.
//!
//! The codes are rows of `wii_signins` (`migrations/0070_wii_signins.sql`), so that both doors share them: the app
//! asks accounts over HTTPS (`accounts::wii_signin`), the game's own screen asks mm on the connection it plays with
//! (`mm::wii_signin`), and the website approves either.
//!
//! Knowing a code gives nothing: only the secret brings the profile, so a code read off a stream or guessed can at
//! most sign that Wii in to the guesser's own account. What is left is a player talked into entering somebody else's
//! code, which the page warns about before its button.

use std::time::Duration;

use rand::{Rng, RngCore};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::playkey::hash_token;

/// How long a code can be entered.
pub const CODE_TTL: Duration = Duration::from_secs(10 * 60);
/// How long the profile can be fetched again once a Wii got it: its answer may be lost on the way.
pub const DELIVERED_TTL: Duration = Duration::from_secs(60);
/// Codes at once at most: guessing stays hopeless and the table small.
pub const MAX_CODES: i64 = 5_000;

/// What a Wii's secret stands for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polled {
    Waiting,
    Approved(Uuid),
    Gone,
}

/// A new (code, secret). `None`: too many are waiting.
pub async fn start(pool: &PgPool) -> sqlx::Result<Option<(String, String)>> {
    sqlx::query("DELETE FROM wii_signins WHERE expires_at <= now()").execute(pool).await?;
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM wii_signins").fetch_one(pool).await?;
    if waiting >= MAX_CODES {
        return Ok(None);
    }
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let secret = hex::encode(bytes);
    // At most one code in 200 is taken, so 20 draws never all miss.
    for _ in 0..20 {
        let code = format!("{:06}", rand::rngs::OsRng.gen_range(0..1_000_000));
        let made = sqlx::query(
            "INSERT INTO wii_signins (secret_hash, code, expires_at) VALUES ($1, $2, now() + make_interval(secs => $3))
             ON CONFLICT DO NOTHING",
        )
        .bind(hash_token(&secret))
        .bind(&code)
        .bind(CODE_TTL.as_secs_f64())
        .execute(pool)
        .await?;
        if made.rows_affected() == 1 {
            return Ok(Some((code, secret)));
        }
    }
    Ok(None)
}

/// Signs the Wii that shows `code` in as `uid`. False: no Wii shows it (or somebody else approved it). The same player
/// again is fine: their first answer may have been lost.
pub async fn approve(pool: &PgPool, code: &str, uid: Uuid) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "UPDATE wii_signins SET uid = $2 WHERE code = $1 AND expires_at > now() AND (uid IS NULL OR uid = $2)",
    )
    .bind(code)
    .bind(uid)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

pub async fn poll(pool: &PgPool, secret: &str) -> sqlx::Result<Polled> {
    let hash = hash_token(secret);
    let row: Option<(Option<Uuid>,)> =
        sqlx::query_as("SELECT uid FROM wii_signins WHERE secret_hash = $1 AND expires_at > now()")
            .bind(&hash)
            .fetch_optional(pool)
            .await?;
    let Some((uid,)) = row else { return Ok(Polled::Gone) };
    let Some(uid) = uid else { return Ok(Polled::Waiting) };
    sqlx::query(
        "UPDATE wii_signins SET delivered_at = now(), expires_at = now() + make_interval(secs => $2)
         WHERE secret_hash = $1 AND delivered_at IS NULL",
    )
    .bind(&hash)
    .bind(DELIVERED_TTL.as_secs_f64())
    .execute(pool)
    .await?;
    Ok(Polled::Approved(uid))
}

/// The Wii stopped waiting: its code brings nothing any more.
pub async fn end(pool: &PgPool, secret: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM wii_signins WHERE secret_hash = $1").bind(hash_token(secret)).execute(pool).await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The game's own sign-in screen, on its connection to mm (docs/rooms-protocol.md, "Signing a Wii in").

/// Client → mm, the first message of a connection: `{"type":"wii-signin","kx":"<64 hex>"}`.
pub const WII_SIGNIN: &str = "wii-signin";
/// mm → client: the digits to show (again with new ones when they ran out), or `error`.
pub const WII_SIGNIN_CODE: &str = "wii-signin-code";
/// mm → client: the account, sealed to the game's key; mm then closes the connection.
pub const WII_SIGNIN_ACCOUNT: &str = "wii-signin-account";
/// What the box is bound to ([`crate::chat::pair_key`], [`crate::chat::box_ad`]); both ends' names are nil uuids.
pub const GROUP: &str = "wii-signin";

#[derive(Debug, Deserialize)]
pub struct WiiSignin {
    /// The game's X25519 public key, made for this sign-in, in hex.
    pub kx: String,
}

/// The account as the sealed text: uid, play key, connect code and display name, a line each. `None`: the key is no
/// key, or the account does not fit a message.
pub fn seal_account(kx: &[u8; 32], account: [&str; 4]) -> Option<(String, String)> {
    let text = account.join("\n");
    if text.len() > crate::chat::MAX_TEXT_BYTES || account.iter().any(|f| f.is_empty() || f.contains('\n')) {
        return None;
    }
    let secret = crate::chat::random_secret();
    let key = crate::chat::pair_key(GROUP, &secret, kx)?;
    let mut nonce = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let nil = Uuid::nil().to_string();
    let ad = crate::chat::box_ad(GROUP, &nil, &nil);
    let sealed = crate::chat::seal(&key, &nonce, &ad, &crate::chat::encode_plaintext(1, &[0; 64], text.as_bytes()));
    Some((hex::encode(crate::chat::kx_public(&secret)), hex::encode(sealed)))
}

/// The other end of [`seal_account`] (tests; the console's is `chat_jobs.cpp`).
pub fn open_account(own_secret: &[u8; 32], kx: &str, sealed: &str) -> Option<[String; 4]> {
    let key = crate::chat::pair_key(GROUP, own_secret, &crate::chat::decode_hex_exact(kx)?)?;
    let nil = Uuid::nil().to_string();
    let sealed = crate::chat::decode_hex(sealed, crate::chat::MAX_BOX_BYTES)?;
    let plain = crate::chat::open(&key, &crate::chat::box_ad(GROUP, &nil, &nil), &sealed)?;
    let (_, _, text) = crate::chat::parse_plaintext(&plain)?;
    let lines: Vec<String> = std::str::from_utf8(text).ok()?.split('\n').map(str::to_string).collect();
    lines.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_sealed_to_one_wii() {
        let own = crate::chat::random_secret();
        let account = ["00000000-0000-0000-0000-000000000001", "play-key", "KNUX#1", "Knuckles の"];
        let (kx, sealed) = seal_account(&crate::chat::kx_public(&own), account).unwrap();
        assert_eq!(open_account(&own, &kx, &sealed).unwrap(), account.map(String::from));
        assert!(open_account(&crate::chat::random_secret(), &kx, &sealed).is_none());
        // A key that gives everybody the same secret, and names that would shift the lines.
        assert!(seal_account(&[0; 32], account).is_none());
        assert!(seal_account(&crate::chat::kx_public(&own), ["a", "b", "c", "d\ne"]).is_none());
        // The longest name an account can have (60 bytes) fits.
        let long = "の".repeat(20);
        assert!(
            seal_account(&crate::chat::kx_public(&own), [account[0], &"k".repeat(43), "WWWW#9999", &long]).is_some()
        );
    }
}
