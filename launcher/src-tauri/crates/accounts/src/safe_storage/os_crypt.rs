//! Chromium's os_crypt (components/os_crypt/sync, as in Electron 34's Chromium 132), the parts
//! that are arithmetic: how a text is encrypted once the key is there. The same on every system
//! this is built for, so the macOS and Linux forms are tested on Windows too.

/// The prefix of a value encrypted with the profile's key (Windows), the Keychain's (macOS), or
/// the fixed password (Linux).
pub const V10: &[u8] = b"v10";
/// The prefix of a value encrypted with the keyring's password (Linux).
pub const V11: &[u8] = b"v11";

/// os_crypt_win.cc: AES-256-GCM with a random 96-bit nonce and no additional data:
/// `"v10" + nonce + ciphertext + tag (16 bytes)`.
pub mod win {
    use aes_gcm::aead::Aead;
    use aes_gcm::{Aes256Gcm, KeyInit, Nonce};

    pub const KEY_LENGTH: usize = 32;
    pub const NONCE_LENGTH: usize = 12;

    pub fn encrypt(key: &[u8; KEY_LENGTH], nonce: &[u8; NONCE_LENGTH], plaintext: &[u8]) -> Vec<u8> {
        let cipher = Aes256Gcm::new(key.into());
        let sealed = cipher.encrypt(Nonce::from_slice(nonce), plaintext).expect("AES-GCM takes a text of this length");
        [super::V10, nonce, &sealed].concat()
    }

    /// The text of a value that starts with "v10". `None` when it is not the key's.
    ///
    /// Chromium ends the whole process on a value of 3 to 14 bytes (it cuts the string past its
    /// end: `out_of_range was thrown in -fno-exceptions mode`, seen with the launcher's Electron);
    /// here such a value is one that does not decrypt.
    pub fn decrypt(key: &[u8; KEY_LENGTH], ciphertext: &[u8]) -> Option<Vec<u8>> {
        let rest = ciphertext.strip_prefix(super::V10)?;
        if rest.len() < NONCE_LENGTH {
            return None;
        }
        let (nonce, sealed) = rest.split_at(NONCE_LENGTH);
        Aes256Gcm::new(key.into()).decrypt(Nonce::from_slice(nonce), sealed).ok()
    }
}

/// os_crypt_mac.mm and os_crypt_linux.cc: AES-128-CBC with PKCS#7 padding and an IV of 16 spaces,
/// the key PBKDF2-HMAC-SHA1 of a password with the salt "saltysalt": `prefix + ciphertext`.
pub mod posix {
    use cbc::cipher::block_padding::Pkcs7;
    use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};

    pub const SALT: &[u8] = b"saltysalt";
    pub const KEY_LENGTH: usize = 16;
    const IV: [u8; 16] = [b' '; 16];
    /// macOS: the Keychain's password, 1003 rounds.
    pub const MAC_ITERATIONS: u32 = 1003;
    /// Linux: the keyring's password (or "peanuts"), 1 round.
    pub const LINUX_ITERATIONS: u32 = 1;
    /// Linux's password when there is no keyring (`v10`).
    pub const LINUX_V10_PASSWORD: &[u8] = b"peanuts";

    pub fn derive_key(password: &[u8], iterations: u32) -> [u8; KEY_LENGTH] {
        let mut key = [0u8; KEY_LENGTH];
        pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, SALT, iterations, &mut key);
        key
    }

    pub fn encrypt(key: &[u8; KEY_LENGTH], prefix: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let sealed = cbc::Encryptor::<aes::Aes128>::new(key.into(), &IV.into()).encrypt_padded_vec_mut::<Pkcs7>(plaintext);
        [prefix, &sealed].concat()
    }

    /// The text of a value without its prefix. `None` when it is not the key's (its length is no
    /// whole number of blocks, or the padding is wrong).
    pub fn decrypt(key: &[u8; KEY_LENGTH], raw_ciphertext: &[u8]) -> Option<Vec<u8>> {
        if raw_ciphertext.is_empty() {
            return None;
        }
        cbc::Decryptor::<aes::Aes128>::new(key.into(), &IV.into()).decrypt_padded_vec_mut::<Pkcs7>(raw_ciphertext).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_values_open_with_their_key_only() {
        let key = [7u8; 32];
        let sealed = win::encrypt(&key, &[9u8; 12], b"tok-1");
        assert_eq!(&sealed[..3], b"v10");
        assert_eq!(&sealed[3..15], &[9u8; 12]);
        assert_eq!(sealed.len(), 3 + 12 + 5 + 16);
        assert_eq!(win::decrypt(&key, &sealed).as_deref(), Some(&b"tok-1"[..]));
        assert_eq!(win::decrypt(&[8u8; 32], &sealed), None);
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(win::decrypt(&key, &changed), None);
        // What ends Electron's process, and a value that is only a nonce.
        for len in 3..=15 {
            assert_eq!(win::decrypt(&key, &sealed[..len]), None, "{len}");
        }
        assert_eq!(win::decrypt(&key, b"tok-1"), None);
        assert_eq!(win::decrypt(&key, &win::encrypt(&key, &[1u8; 12], b"")).as_deref(), Some(&b""[..]));
    }

    #[test]
    fn mac_and_linux_values_are_blocks_under_a_derived_key() {
        let key = posix::derive_key(b"a password", posix::MAC_ITERATIONS);
        for len in [0usize, 1, 15, 16, 17, 100] {
            let text: Vec<u8> = (0..len).map(|i| b'a' + (i % 26) as u8).collect();
            let sealed = posix::encrypt(&key, V10, &text);
            assert_eq!(sealed.len(), 3 + (len / 16 + 1) * 16, "{len}");
            assert_eq!(posix::decrypt(&key, &sealed[3..]).as_deref(), Some(&text[..]), "{len}");
        }
        assert_eq!(posix::decrypt(&key, b""), None);
        assert_eq!(posix::decrypt(&key, &[0u8; 15]), None);
        let other = posix::derive_key(b"another", posix::MAC_ITERATIONS);
        // (a wrong key leaves padding that is wrong, but for about one text in 256)
        let sealed = posix::encrypt(&key, V10, b"0123456789abcdef0123456789abcdef");
        assert_ne!(posix::decrypt(&other, &sealed[3..]).as_deref(), Some(&b"0123456789abcdef0123456789abcdef"[..]));
    }

    /// Chromium's own constants (os_crypt_linux.cc): the key of "peanuts" and the key of no
    /// password at all, both with one round.
    #[test]
    fn the_linux_keys_are_chromiums() {
        assert_eq!(
            posix::derive_key(posix::LINUX_V10_PASSWORD, posix::LINUX_ITERATIONS),
            [0xfd, 0x62, 0x1f, 0xe5, 0xa2, 0xb4, 0x02, 0x53, 0x9d, 0xfa, 0x14, 0x7c, 0xa9, 0x27, 0x27, 0x78]
        );
        assert_eq!(
            posix::derive_key(b"", posix::LINUX_ITERATIONS),
            [0xd0, 0xd0, 0xec, 0x9c, 0x7d, 0x77, 0xd4, 0x3a, 0xc5, 0x41, 0x87, 0xfa, 0x48, 0x18, 0xd1, 0x7f]
        );
    }
}
