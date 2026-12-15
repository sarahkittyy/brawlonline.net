//! os_crypt_mac.mm and keychain_password_mac.mm: the key of the launcher on macOS.
//!
//! The key is PBKDF2 of a password kept in the login Keychain as a generic password, service
//! "<app name> Safe Storage", account "<app name> Key" (Electron's names, the app name appended to
//! " Safe Storage" and " Key" as Electron's framework has them; Chromium's own are "Chromium Safe
//! Storage" and "Chromium"). When there is none, a new password is stored: 16 random bytes in
//! base64. The first use may ask the user to allow the Keychain's use.
//!
//! Checked on a Mac against a scratch keychain (`with_keychain`, the test below): the item's
//! service and account, a new password stored when there is none, a second launcher reading the
//! first one's tokens. Not checked against the Electron launcher's own item in a player's login
//! Keychain (the test never touches the login Keychain).

use super::os_crypt::{posix, V10};
use super::OsCrypt;
use std::sync::OnceLock;

/// errSecItemNotFound.
const ITEM_NOT_FOUND: i32 = -25300;

pub struct MacOsCrypt {
    service: String,
    account: String,
    /// The keychain the password is in: None for the user's own (the login Keychain).
    keychain: Option<security_framework::os::macos::keychain::SecKeychain>,
    /// Asked of the Keychain once, at the first use (`None`: it was refused).
    key: OnceLock<Option<[u8; posix::KEY_LENGTH]>>,
}

impl MacOsCrypt {
    /// `app_name`: `app.getName()`.
    pub fn new(app_name: &str) -> Self {
        Self { service: format!("{app_name} Safe Storage"), account: format!("{app_name} Key"), keychain: None, key: OnceLock::new() }
    }

    /// The same with the password in `keychain` (a test's scratch keychain) instead of the user's.
    pub fn with_keychain(app_name: &str, keychain: security_framework::os::macos::keychain::SecKeychain) -> Self {
        Self { keychain: Some(keychain), ..Self::new(app_name) }
    }

    fn read_password(&self) -> Result<Vec<u8>, security_framework::base::Error> {
        match &self.keychain {
            None => security_framework::passwords::get_generic_password(&self.service, &self.account),
            Some(keychain) => keychain.find_generic_password(&self.service, &self.account).map(|(password, _)| password.to_vec()),
        }
    }

    fn store_password(&self, password: &[u8]) -> Result<(), security_framework::base::Error> {
        match &self.keychain {
            None => security_framework::passwords::set_generic_password(&self.service, &self.account, password),
            Some(keychain) => keychain.set_generic_password(&self.service, &self.account, password),
        }
    }

    fn key(&self) -> Option<&[u8; posix::KEY_LENGTH]> {
        self.key
            .get_or_init(|| {
                let password = match self.read_password() {
                    Ok(password) => password,
                    Err(err) if err.code() == ITEM_NOT_FOUND => {
                        // AddRandomPasswordToKeychain
                        let mut random = [0u8; 16];
                        getrandom::fill(&mut random).ok()?;
                        let password = ppo_ipc::js::base64_encode(&random).into_bytes();
                        self.store_password(&password).ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::os::macos::keychain::CreateOptions;

    /// A keychain of the test's own in the temp folder, deleted at the end (never the login one).
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::process::Command::new("/usr/bin/security").arg("delete-keychain").arg(&self.0).output();
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn the_key_is_a_password_kept_under_electrons_names_and_a_second_launcher_reads_the_tokens() {
        let path = std::env::temp_dir().join(format!("ppo-safe-storage-{}.keychain-db", std::process::id()));
        let scratch = Scratch(path.clone());
        let mut keychain = CreateOptions::new().password("scratch").create(&path).unwrap();
        keychain.unlock(Some("scratch")).unwrap();

        let first = MacOsCrypt::with_keychain("Brawl Online Test", keychain.clone());
        assert!(first.is_encryption_available());
        let sealed = first.encrypt_string(b"a refresh token").unwrap();
        assert!(sealed.starts_with(V10));
        // The item, as `security` finds it.
        let found = std::process::Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", "Brawl Online Test Safe Storage", "-a", "Brawl Online Test Key"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(found.status.success(), "{}", String::from_utf8_lossy(&found.stderr));
        // A second launcher (a new start) reads the stored password, so the same key.
        let second = MacOsCrypt::with_keychain("Brawl Online Test", keychain.clone());
        assert_eq!(second.decrypt_string(&sealed).unwrap(), b"a refresh token");
        // Another app name has a password of its own: not the same key.
        let other = MacOsCrypt::with_keychain("Another App", keychain);
        assert_ne!(other.decrypt_string(&sealed).as_deref(), Some(b"a refresh token".as_slice()));
        drop(scratch);
    }
}
