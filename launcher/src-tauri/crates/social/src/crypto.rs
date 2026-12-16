//! The chat crypto of docs/chat-protocol.md §4, for the launcher's direct messages
//! (docs/social-protocol.md). Byte for byte the same as Dolphin's (Monocypher) and the server's
//! (`common::chat`, RustCrypto): Ed25519 identity keys and signatures, X25519 session keys,
//! BLAKE2b-256 pair keys and XChaCha20-Poly1305 boxes laid out as `nonce ‖ mac ‖ ciphertext`.
//!
//! In the launcher only (the page never sees a key).
//!
//! The dalek and RustCrypto crates do the work. Where their answers differ from those of the noble
//! libraries (@noble/curves, @noble/hashes, @noble/ciphers) that installed launchers check with,
//! noble's is kept (see `verify`).

use blake2::digest::consts::U32;
use blake2::Blake2b;
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{KeyInit, Tag, XChaCha20Poly1305, XNonce};
use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::IsIdentity;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha512};

const KX_LABEL: &str = "brawlonline-chat-kx-v1";
const KEY_LABEL: &str = "brawlonline-chat-key-v1";
const MSG_LABEL: &str = "brawlonline-chat-msg-v1";
const BOX_LABEL: &str = "brawlonline-chat-box-v1";

/// Longest message text in bytes.
pub const MAX_TEXT_BYTES: usize = 300;
/// Longest box the server relays.
pub const MAX_BOX_BYTES: usize = 512;
const PLAINTEXT_VERSION: u8 = 1;
const PLAINTEXT_OVERHEAD: usize = 1 + 8 + 64;
const NONCE_BYTES: usize = 24;
const MAC_BYTES: usize = 16;

/// `label ‖ 0 ‖ group ‖ 0`
fn labelled(label: &str, group: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(label.len() + group.len() + 2);
    out.extend_from_slice(label.as_bytes());
    out.push(0);
    out.extend_from_slice(group.as_bytes());
    out.push(0);
    out
}

pub fn to_hex(b: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(b.len() * 2);
    for byte in b {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

/// Decodes hex of exactly `bytes` bytes (either case); `None` otherwise.
pub fn from_hex(s: &str, bytes: Option<usize>) -> Option<Vec<u8>> {
    // `s.length` is in UTF-16 units, but a string that is all hex digits has as many bytes.
    if s.len() % 2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    if let Some(bytes) = bytes {
        if s.len() != bytes * 2 {
            return None;
        }
    }
    let digit = |c: u8| (c as char).to_digit(16).expect("a hex digit") as u8;
    Some(s.as_bytes().chunks(2).map(|pair| digit(pair[0]) << 4 | digit(pair[1])).collect())
}

/// `fromHex` of a value that may not be a string (`typeof s !== "string"`: `None`).
pub fn from_hex_value(s: Option<&serde_json::Value>, bytes: Option<usize>) -> Option<Vec<u8>> {
    from_hex(s?.as_str()?, bytes)
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).expect("the system's random bytes");
    out
}

pub fn random_secret() -> [u8; 32] {
    random_bytes()
}

pub fn identity_public(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

pub fn kx_public(secret: &[u8; 32]) -> [u8; 32] {
    x25519_dalek::x25519(*secret, x25519_dalek::X25519_BASEPOINT_BYTES)
}

/// noble's `Point.fromBytes(bytes, zip215 = false)`: a point of the curve in its one canonical
/// encoding (y below the field's prime, and no sign bit on x = 0). dalek's `decompress` takes the
/// other encodings too, so the point is written back and compared.
fn canonical_point(bytes: &[u8]) -> Option<EdwardsPoint> {
    let bytes: [u8; 32] = bytes.try_into().ok()?;
    let point = CompressedEdwardsY(bytes).decompress()?;
    (point.compress().0 == bytes).then_some(point)
}

/// noble's `ed25519.verify(sig, msg, idKey, { zip215: false })`, as installed launchers check:
/// canonical encodings of the key and of R, s below the group's order, a key that is not of small
/// order, and the equation with the cofactor, `[8]sB = [8]R + [8]kA`.
///
/// This is not ed25519-dalek's `verify_strict` (the server's check), which wants `sB = R + kA` and
/// refuses an R of small order: a signature whose R has a part of small order passes here and
/// fails there: the launcher shows such a DM, and the server refuses it in a report
/// (tests/golden/crypto.json, "R plus the small point"). Every launcher shows the same lines.
fn verify(id_key: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    if sig.len() != 64 {
        return false;
    }
    let (Some(a), Some(r)) = (canonical_point(id_key), canonical_point(&sig[..32])) else {
        return false;
    };
    let s_bytes: [u8; 32] = sig[32..].try_into().expect("32 bytes");
    let Some(s) = Option::<Scalar>::from(Scalar::from_canonical_bytes(s_bytes)) else {
        return false;
    };
    if a.is_small_order() {
        return false;
    }
    let mut hash = Sha512::new();
    hash.update(&sig[..32]);
    hash.update(id_key);
    hash.update(msg);
    let k = Scalar::from_bytes_mod_order_wide(&hash.finalize().into());
    // sB - kA
    let sb_ka = EdwardsPoint::vartime_double_scalar_mul_basepoint(&k, &-a, &s);
    (r - sb_ka).mul_by_cofactor().is_identity()
}

fn sign(id_seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    SigningKey::from_bytes(id_seed).sign(msg).to_bytes()
}

/// True for an identity key the server would take: a valid point that is not of small order.
pub fn is_valid_identity_key(key: &[u8]) -> bool {
    canonical_point(key).is_some_and(|p| !p.is_small_order())
}

fn kx_signed_bytes(group: &str, kx: &[u8]) -> Vec<u8> {
    let mut msg = labelled(KX_LABEL, group);
    msg.extend_from_slice(kx);
    msg
}

pub fn sign_kx(id_seed: &[u8; 32], group: &str, kx: &[u8]) -> [u8; 64] {
    sign(id_seed, &kx_signed_bytes(group, kx))
}

pub fn verify_kx(id_key: &[u8], group: &str, kx: &[u8], sig: &[u8]) -> bool {
    verify(id_key, &kx_signed_bytes(group, kx), sig)
}

/// The key two sides share in `group`; `None` when their key is of small order.
pub fn pair_key(group: &str, own_secret: &[u8; 32], their_kx: &[u8]) -> Option<[u8; 32]> {
    let their: [u8; 32] = their_kx.try_into().ok()?;
    let shared = x25519_dalek::x25519(*own_secret, their);
    if shared.iter().all(|b| *b == 0) {
        return None;
    }
    let own = kx_public(own_secret);
    let (lo, hi) = if own <= their { (own, their) } else { (their, own) };
    let mut hash = Blake2b::<U32>::new();
    hash.update(labelled(KEY_LABEL, group));
    hash.update(shared);
    hash.update(lo);
    hash.update(hi);
    Some(hash.finalize().into())
}

fn message_signed_bytes(group: &str, from: &str, seq: u64, text: &[u8]) -> Vec<u8> {
    let mut msg = labelled(MSG_LABEL, group);
    msg.extend_from_slice(from.as_bytes());
    msg.push(0);
    msg.extend_from_slice(&seq.to_le_bytes());
    msg.extend_from_slice(text);
    msg
}

pub fn sign_message(id_seed: &[u8; 32], group: &str, from: &str, seq: u64, text: &[u8]) -> [u8; 64] {
    sign(id_seed, &message_signed_bytes(group, from, seq, text))
}

pub fn verify_message(id_key: &[u8], group: &str, from: &str, seq: u64, text: &[u8], sig: &[u8]) -> bool {
    verify(id_key, &message_signed_bytes(group, from, seq, text), sig)
}

pub fn encode_plaintext(seq: u64, sig: &[u8], text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + sig.len() + text.len());
    out.push(PLAINTEXT_VERSION);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(sig);
    out.extend_from_slice(text);
    out
}

/// A plaintext's parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plaintext {
    pub seq: u64,
    pub sig: [u8; 64],
    pub text: Vec<u8>,
}

/// A plaintext's parts; `None` for another version or a text that is empty or too long.
pub fn parse_plaintext(p: &[u8]) -> Option<Plaintext> {
    if p.len() <= PLAINTEXT_OVERHEAD || p.len() > PLAINTEXT_OVERHEAD + MAX_TEXT_BYTES || p[0] != PLAINTEXT_VERSION {
        return None;
    }
    Some(Plaintext {
        seq: u64::from_le_bytes(p[1..9].try_into().expect("8 bytes")),
        sig: p[9..PLAINTEXT_OVERHEAD].try_into().expect("64 bytes"),
        text: p[PLAINTEXT_OVERHEAD..].to_vec(),
    })
}

pub fn box_ad(group: &str, from: &str, to: &str) -> Vec<u8> {
    let mut ad = labelled(BOX_LABEL, group);
    ad.extend_from_slice(from.as_bytes());
    ad.push(0);
    ad.extend_from_slice(to.as_bytes());
    ad
}

/// `nonce(24) ‖ mac(16) ‖ ciphertext` (Monocypher's `crypto_aead_lock` layout).
pub fn seal(key: &[u8; 32], nonce: &[u8; 24], ad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut ct = plaintext.to_vec();
    let mac = XChaCha20Poly1305::new(key.into())
        .encrypt_in_place_detached(XNonce::from_slice(nonce), ad, &mut ct)
        .expect("a message this short seals");
    let mut out = Vec::with_capacity(NONCE_BYTES + MAC_BYTES + ct.len());
    out.extend_from_slice(nonce);
    out.extend_from_slice(&mac);
    out.extend_from_slice(&ct);
    out
}

pub fn random_nonce() -> [u8; 24] {
    random_bytes()
}

/// Opens a box made by `seal`; `None` if it is too short or does not authenticate.
pub fn open(key: &[u8; 32], ad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < NONCE_BYTES + MAC_BYTES {
        return None;
    }
    let nonce = &sealed[..NONCE_BYTES];
    let mac = &sealed[NONCE_BYTES..NONCE_BYTES + MAC_BYTES];
    let mut plain = sealed[NONCE_BYTES + MAC_BYTES..].to_vec();
    XChaCha20Poly1305::new(key.into())
        .decrypt_in_place_detached(XNonce::from_slice(nonce), ad, &mut plain, Tag::from_slice(mac))
        .ok()?;
    Some(plain)
}

/// The group a launcher signs its session key under (docs/social-protocol.md §2).
pub fn session_group(uid: &str) -> String {
    format!("dm-{uid}")
}

/// The group of a DM conversation: both uids in byte order.
pub fn dm_group(a: &str, b: &str) -> String {
    // `a <= b` on JavaScript strings: by UTF-16 code units.
    if ppo_common::js::compare(a, b).is_le() {
        format!("dm-{a}-{b}")
    } else {
        format!("dm-{b}-{a}")
    }
}

#[cfg(test)]
mod tests {
    //! The chat crypto (the chat cleaner's cases are in chat_text.rs).
    use super::*;
    use crate::chat_text::MAX_TEXT_BYTES;
    use serde_json::json;

    // docs/chat-protocol.md §4's test vectors (also server/crates/common/src/chat.rs and Dolphin's
    // ChatCryptoTest.cpp).
    const GROUP: &str = "room-KFQB-12";
    const SENDER: &str = "11111111-1111-4111-8111-111111111111";
    const RECIPIENT: &str = "22222222-2222-4222-8222-222222222222";
    const TEXT: &str = "hello \u{ff57}\u{ff4f}\u{ff52}\u{ff4c}\u{ff44} \u{306d}\u{3053}";

    fn bytes<const N: usize>(start: usize) -> [u8; N] {
        std::array::from_fn(|i| ((start + i) & 0xff) as u8)
    }

    const SENDER_ID_KEY: &str = "03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8";
    const RECIPIENT_ID_KEY: &str = "29acbae141bccaf0b22e1a94d34d0bc7361e526d0bfe12c89794bc9322966dd7";
    const SENDER_KX: &str = "79a631eede1bf9c98f12032cdeadd0e7a079398fc786b88cc846ec89af85a51a";
    const RECIPIENT_KX: &str = "675dd574ed7789310b3d2e7681f3790b466c773b1521fecf36577958371ea52f";
    const SENDER_KX_SIG: &str = "47ec39ad5b0e785b3ad40d3afb9d876439e9cbfc6ccc4c36bc8e0e2778b11581ff51f27cce788697fdf08e404a897a7a4fff7b0b2f084cbfab00288ce939250d";
    const PAIR_KEY: &str = "b58346539534a6603561da2c02479171669efd69a12ccc8114ba6d570ec54fc5";
    const MESSAGE_SIG: &str = "655a160d056df1f602c0aa45e60e8c9002956eff9d3ec1f96c65a447d180715e748199ea5b8c356e62a120f1278ecd49dbd038dd5114d1d4f7115c2ac168660a";
    const PLAINTEXT: &str = "010100000000000000655a160d056df1f602c0aa45e60e8c9002956eff9d3ec1f96c65a447d180715e748199ea5b8c356e62a120f1278ecd49dbd038dd5114d1d4f7115c2ac168660a68656c6c6f20efbd97efbd8fefbd92efbd8cefbd8420e381ade38193";
    const AD: &str = "627261776c6f6e6c696e652d636861742d626f782d763100726f6f6d2d4b4651422d31320031313131313131312d313131312d343131312d383131312d3131313131313131313131310032323232323232322d323232322d343232322d383232322d323232323232323232323232";
    const BOX: &str = "808182838485868788898a8b8c8d8e8f90919293949596972006179349a1893a3f0f1207a3f24df6a4210813228f3094a7319f3945640c4c55a3a6b54d78bff9f56e520e248754480102d74ec7034e692b38caddc70c057d50bff23530fa4e1d4f4a563f23b3e9b4eecd2101486f3a1a5a0111b29cbdd0d3168dc69757a22428c3b191ac6cb7289fd9dd2f6722";

    fn hex(s: &str) -> Vec<u8> {
        from_hex(s, None).unwrap()
    }

    fn key(s: &str) -> [u8; 32] {
        hex(s).try_into().unwrap()
    }

    #[test]
    fn matches_the_protocols_test_vectors() {
        let sender_seed: [u8; 32] = bytes(0x00);
        let recipient_seed: [u8; 32] = bytes(0x20);
        let sender_kx_secret: [u8; 32] = bytes(0x40);
        let recipient_kx_secret: [u8; 32] = bytes(0x60);
        let text = TEXT.as_bytes();

        assert_eq!(to_hex(&identity_public(&sender_seed)), SENDER_ID_KEY);
        assert_eq!(to_hex(&identity_public(&recipient_seed)), RECIPIENT_ID_KEY);
        let skx = kx_public(&sender_kx_secret);
        let rkx = kx_public(&recipient_kx_secret);
        assert_eq!(to_hex(&skx), SENDER_KX);
        assert_eq!(to_hex(&rkx), RECIPIENT_KX);
        assert_eq!(to_hex(&sign_kx(&sender_seed, GROUP, &skx)), SENDER_KX_SIG);
        let key = pair_key(GROUP, &sender_kx_secret, &rkx).unwrap();
        assert_eq!(to_hex(&key), PAIR_KEY);
        assert_eq!(to_hex(&pair_key(GROUP, &recipient_kx_secret, &skx).unwrap()), PAIR_KEY);
        let sig = sign_message(&sender_seed, GROUP, SENDER, 1, text);
        assert_eq!(to_hex(&sig), MESSAGE_SIG);
        let pt = encode_plaintext(1, &sig, text);
        assert_eq!(to_hex(&pt), PLAINTEXT);
        let ad = box_ad(GROUP, SENDER, RECIPIENT);
        assert_eq!(to_hex(&ad), AD);
        assert_eq!(to_hex(&seal(&key, &bytes(0x80), &ad, &pt)), BOX);
    }

    #[test]
    fn opens_and_verifies_the_vector_box_and_refuses_tampering() {
        let key = key(PAIR_KEY);
        let ad = hex(AD);
        let sealed = hex(BOX);
        let pt = open(&key, &ad, &sealed).unwrap();
        let parsed = parse_plaintext(&pt).unwrap();
        assert_eq!(parsed.seq, 1);
        assert_eq!(String::from_utf8(parsed.text.clone()).unwrap(), TEXT);
        assert!(verify_message(&hex(SENDER_ID_KEY), GROUP, SENDER, 1, &parsed.text, &parsed.sig));
        assert!(!verify_message(&hex(SENDER_ID_KEY), GROUP, SENDER, 2, &parsed.text, &parsed.sig));
        assert!(verify_kx(&hex(SENDER_ID_KEY), GROUP, &hex(SENDER_KX), &hex(SENDER_KX_SIG)));
        assert!(!verify_kx(&hex(SENDER_ID_KEY), "room-KFQB-13", &hex(SENDER_KX), &hex(SENDER_KX_SIG)));
        for i in [0, 30, sealed.len() - 1] {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert_eq!(open(&key, &ad, &bad), None);
        }
        assert_eq!(open(&key, &box_ad(GROUP, SENDER, SENDER), &sealed), None);
        assert_eq!(open(&key, &ad, &sealed[..39]), None);
    }

    #[test]
    fn refuses_small_order_keys_and_bad_plaintexts() {
        let sender_kx_secret: [u8; 32] = bytes(0x40);
        assert_eq!(pair_key(GROUP, &sender_kx_secret, &[0u8; 32]), None);
        assert!(is_valid_identity_key(&hex(SENDER_ID_KEY)));
        assert!(!is_valid_identity_key(&[0u8; 32]));
        let mut ident = [0u8; 32];
        ident[0] = 1; // the identity point
        assert!(!is_valid_identity_key(&ident));
        let sig = [0u8; 64];
        assert_eq!(parse_plaintext(&encode_plaintext(1, &sig, &[])), None);
        assert_eq!(parse_plaintext(&encode_plaintext(1, &sig, &vec![0u8; MAX_TEXT_BYTES + 1])), None);
        let mut v2 = encode_plaintext(1, &sig, &[65]);
        v2[0] = 2;
        assert_eq!(parse_plaintext(&v2), None);
        assert_eq!(from_hex("abc", None), None);
        assert_eq!(from_hex("zz", None), None);
        assert_eq!(from_hex("00", Some(2)), None);
        assert_eq!(from_hex_value(Some(&json!(7)), None), None);
    }

    #[test]
    fn names_dm_groups_the_same_from_both_sides() {
        assert_eq!(dm_group(SENDER, RECIPIENT), format!("dm-{SENDER}-{RECIPIENT}"));
        assert_eq!(dm_group(RECIPIENT, SENDER), dm_group(SENDER, RECIPIENT));
    }
}
