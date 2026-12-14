//! Electron's `safeStorage` (shell/browser/api/electron_api_safe_storage.cc over Chromium's
//! os_crypt), which the session store encrypts the session tokens with: what this writes Electron
//! reads in the same profile, and the reverse.
//!
//! - Windows ([`windows`]): the key is in the profile's `Local State`, protected with DPAPI.
//!   Checked both ways with the launcher's Electron (tests/electron_live.rs).
//! - macOS ([`mac`]): the key is derived from a password in the login Keychain. Written from
//!   Chromium's source; the Keychain calls have not been run.
//! - Linux ([`linux`]): the key is derived from a password in the desktop's keyring. The choice of
//!   the keyring and the arithmetic are tested; the Secret Service calls have not been run, and
//!   KWallet is not ported.
//!
//! Electron refuses safeStorage before the app is ready ("safeStorage cannot be used before app
//! is ready", and `isEncryptionAvailable()` false). This has no such time: it is made when the
//! accounts are set up.

pub mod os_crypt;

pub mod linux;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(windows)]
pub mod windows;

use crate::session_store::Cipher;
use std::path::Path;
use std::sync::Arc;

/// The system's half of os_crypt (`OSCrypt` in components/os_crypt/sync): the key and what is
/// done with it. `None` is the original's `false`.
pub trait OsCrypt: Send + Sync {
    /// `OSCrypt::IsEncryptionAvailable()`.
    fn is_encryption_available(&self) -> bool;
    /// `OSCrypt::EncryptString(plaintext, &ciphertext)`.
    fn encrypt_string(&self, plaintext: &[u8]) -> Option<Vec<u8>>;
    /// `OSCrypt::DecryptString(ciphertext, &plaintext)`.
    fn decrypt_string(&self, ciphertext: &[u8]) -> Option<Vec<u8>>;
}

/// A system without os_crypt's key.
pub struct Unavailable;

impl OsCrypt for Unavailable {
    fn is_encryption_available(&self) -> bool {
        false
    }

    fn encrypt_string(&self, _: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn decrypt_string(&self, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// Electron's `safeStorage`, with its error messages.
#[derive(Clone)]
pub struct SafeStorage(Arc<dyn OsCrypt>);

impl SafeStorage {
    pub fn new(os: Arc<dyn OsCrypt>) -> Self {
        Self(os)
    }

    /// The safeStorage of the launcher: `app_name` is `app.getName()` (the Keychain item is named
    /// after it on macOS), `user_data` is `app.getPath("userData")` (the key is in its `Local
    /// State` on Windows, which is made here when the profile has none: see [`windows`]).
    pub fn for_app(app_name: &str, user_data: &Path) -> Self {
        #[cfg(windows)]
        {
            let _ = app_name;
            Self::new(Arc::new(windows::WindowsOsCrypt::init(user_data)))
        }
        #[cfg(target_os = "macos")]
        {
            let _ = user_data;
            Self::new(Arc::new(mac::MacOsCrypt::new(app_name)))
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = user_data;
            Self::new(Arc::new(linux::LinuxOsCrypt::for_app(app_name)))
        }
    }
}

impl Cipher for SafeStorage {
    fn is_encryption_available(&self) -> bool {
        self.0.is_encryption_available()
    }

    fn encrypt_string(&self, plain: &str) -> Result<Vec<u8>, String> {
        if !self.0.is_encryption_available() {
            return Err("Error while encrypting the text provided to safeStorage.encryptString. Encryption is not available.".to_owned());
        }
        self.0
            .encrypt_string(plain.as_bytes())
            .ok_or_else(|| "Error while encrypting the text provided to safeStorage.encryptString.".to_owned())
    }

    fn decrypt_string(&self, encrypted: &[u8]) -> Result<String, String> {
        if !self.0.is_encryption_available() {
            return Err("Error while decrypting the ciphertext provided to safeStorage.decryptString. Decryption is not available.".to_owned());
        }
        if encrypted.is_empty() {
            return Ok(String::new());
        }
        if !encrypted.starts_with(os_crypt::V10) && !encrypted.starts_with(os_crypt::V11) {
            return Err(
                "Error while decrypting the ciphertext provided to safeStorage.decryptString. Ciphertext does not appear to be encrypted."
                    .to_owned(),
            );
        }
        match self.0.decrypt_string(encrypted) {
            Some(plain) => Ok(String::from_utf8_lossy(&plain).into_owned()),
            None => Err("Error while decrypting the ciphertext provided to safeStorage.decryptString.".to_owned()),
        }
    }
}
