//! os_crypt_mac.mm and keychain_password_mac.mm: the key of the launcher on macOS.
//!
//! NOT VERIFIED: written from Chromium's and Electron's source, and never compiled or run (the
//! port is made on Windows). To check on a Mac, beside the launcher's Electron in a scratch
//! profile: the Keychain item's service and account names, and that each reads the other's tokens.
//!
//! The key is PBKDF2 of a password kept in the login Keychain as a generic password, service
//! "<app name> Safe Storage", account "<app name> Key" (Electron's names; Chromium's own are
//! "Chromium Safe Storage" and "Chromium"). When there is none, a new password is stored: 16
//! random bytes in base64. The first use may ask the user to allow the Keychain's use.

use super::os_crypt::{posix, V10};
use super::OsCrypt;
use std::sync::OnceLock;

/// errSecItemNotFound.
const ITEM_NOT_FOUND: i32 = -25300;

pub struct MacOsCrypt {
    service: String,
    account: String,
    /// Asked of the Keychain once, at the first use (`None`: it was refused).
    key: OnceLock<Option<[u8; posix::KEY_LENGTH]>>,
}

impl MacOsCrypt {
    /// `app_name`: `app.getName()`.
    pub fn new(app_name: &str) -> Self {
        Self { service: format!("{app_name} Safe Storage"), account: format!("{app_name} Key"), key: OnceLock::new() }
    }

    fn key(&self) -> Option<&[u8; posix::KEY_LENGTH]> {
        self.key
            .get_or_init(|| {
                let password = match security_framework::passwords::get_generic_password(&self.service, &self.account) {
                    Ok(password) => password,
                    Err(err) if err.code() == ITEM_NOT_FOUND => {
                        // AddRandomPasswordToKeychain
                        let mut random = [0u8; 16];
                        getrandom::fill(&mut random).ok()?;
                        let password = ppo_ipc::js::base64_encode(&random).into_bytes();
                        security_framework::passwords::set_generic_password(&self.service, &self.account, &password).ok()?;
                        password
                    }
                    Err(_) => return None,
                };
                Some(posix::derive_key(&password, posix::MAC_ITERATIONS))
            })
            .as_ref()
    }
}

impl OsCrypt for MacOsCrypt {
    fn is_encryption_available(&self) -> bool {
        self.key().is_some()
    }

    fn encrypt_string(&self, plaintext: &[u8]) -> Option<Vec<u8>> {
        if plaintext.is_empty() {
            return Some(Vec::new());
        }
        Some(posix::encrypt(self.key()?, V10, plaintext))
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Option<Vec<u8>> {
        if ciphertext.is_empty() {
            return Some(Vec::new());
        }
        // Without the prefix it is taken for old data saved as clear text, and given back as it is.
        let Some(raw) = ciphertext.strip_prefix(V10) else {
            return Some(ciphertext.to_vec());
        };
        posix::decrypt(self.key()?, raw)
    }
}
