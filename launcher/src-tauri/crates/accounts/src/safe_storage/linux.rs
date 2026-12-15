//! os_crypt_linux.cc, key_storage_linux.cc, key_storage_util_linux.cc, key_storage_libsecret.cc
//! and base/nix/xdg_util.cc (Chromium 132, Electron 34): the key of the launcher on Linux.
//!
//! How Electron's safeStorage works there:
//! - The keyring is chosen by `--password-store=<name>` when given, else by the desktop
//!   ([`desktop_environment`], [`select_backend`]): the Secret Service (libsecret) on GNOME,
//!   Cinnamon, Deepin, Pantheon, UKUI, Unity and XFCE, KWallet on KDE 4 to 6, none elsewhere
//!   (`basic_text`).
//! - With a keyring, the key is PBKDF2 (one round) of a password the keyring keeps; values are
//!   "v11" + AES-128-CBC. When the keyring has no password for the app, a new one is stored: 16
//!   random bytes in base64.
//! - Without one (no keyring, or it does not answer), `isEncryptionAvailable()` is false (the
//!   launcher never calls `setUsePlainTextEncryption`), so the session store keeps `plain:`
//!   tokens; "v10" values (the fixed password "peanuts") are still read when there is a keyring.
//!
//! The arithmetic, the choice of the keyring and what is done with its password are here for
//! every system, and tested. The keyring itself ([`Keyring`]):
//! - the Secret Service ([`secret_service`]): written from Chromium's source, checked both ways on
//!   2026-12-15 (UNIX_BUILD.md, "Linux, round four") on scratch gnome-keyrings: Electron 0.2.48
//!   signed in first (its item "Chromium Safe Storage", application "Brawl Online") and the Rust
//!   launcher on the same profile restored the session; and the Rust launcher signed in first,
//!   stored the same item, and Electron restored the session.
//! - KWallet: not ported. On KDE the Rust launcher has no key: it keeps `plain:` tokens (which
//!   Electron reads) and cannot read the "v11" ones Electron stored (a new login once).

use super::os_crypt::{posix, V10, V11};
use super::OsCrypt;
use std::sync::{Arc, OnceLock};

/// base::nix::DesktopEnvironment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopEnvironment {
    Other,
    Cinnamon,
    Deepin,
    Gnome,
    Kde3,
    Kde4,
    Kde5,
    Kde6,
    Lxqt,
    Pantheon,
    Ukui,
    Unity,
    Xfce,
}

/// base::nix::GetDesktopEnvironment: `env` is the process's environment.
pub fn desktop_environment(env: &dyn Fn(&str) -> Option<String>) -> DesktopEnvironment {
    use DesktopEnvironment::*;
    // XDG_CURRENT_DESKTOP is the newest standard circa 2012.
    if let Some(current) = env("XDG_CURRENT_DESKTOP") {
        // It could have multiple values separated by colon in priority order.
        for value in current.split(':').map(str::trim).filter(|value| !value.is_empty()) {
            match value {
                "Unity" => {
                    // gnome-fallback sessions set XDG_CURRENT_DESKTOP to Unity; DESKTOP_SESSION can
                    // be gnome-fallback or gnome-fallback-compiz.
                    return if env("DESKTOP_SESSION").is_some_and(|session| session.contains("gnome-fallback")) {
                        Gnome
                    } else {
                        Unity
                    };
                }
                "Deepin" => return Deepin,
                "GNOME" => return Gnome,
                "X-Cinnamon" => return Cinnamon,
                "KDE" => {
                    return match env("KDE_SESSION_VERSION").as_deref() {
                        Some("5") => Kde5,
                        Some("6") => Kde6,
                        _ => Kde4,
                    };
                }
                "Pantheon" => return Pantheon,
                "XFCE" => return Xfce,
                "UKUI" => return Ukui,
                "LXQt" => return Lxqt,
                _ => {}
            }
        }
    }
    // DESKTOP_SESSION was what everyone used in 2010.
    if let Some(session) = env("DESKTOP_SESSION") {
        match session.as_str() {
            "deepin" => return Deepin,
            "gnome" | "mate" => return Gnome,
            "kde4" | "kde-plasma" => return Kde4,
            // This may mean KDE4 on newer systems, so we have to check.
            "kde" => return if env("KDE_SESSION_VERSION").is_some() { Kde4 } else { Kde3 },
            "ukui" => return Ukui,
            _ if session.contains("xfce") || session == "xubuntu" => return Xfce,
            _ => {}
        }
    }
    // Fall back on some older environment variables. Useful particularly in the
    // DESKTOP_SESSION=default case.
    if env("GNOME_DESKTOP_SESSION_ID").is_some() {
        return Gnome;
    }
    if env("KDE_FULL_SESSION").is_some() {
        return if env("KDE_SESSION_VERSION").is_some() { Kde4 } else { Kde3 };
    }
    Other
}

/// os_crypt::SelectedLinuxBackend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    BasicText,
    GnomeLibsecret,
    Kwallet,
    Kwallet5,
    Kwallet6,
}

/// os_crypt::SelectBackend: `store` is `--password-store`'s value ("" without it). (The backend
/// preference file is read only with `--enable-encryption-selection`, which the launcher never
/// passes: the backends are used.)
pub fn select_backend(store: &str, desktop: DesktopEnvironment) -> Backend {
    use DesktopEnvironment::*;
    // Explicitly requesting a store overrides other production logic.
    match store {
        "kwallet" => return Backend::Kwallet,
        "kwallet5" => return Backend::Kwallet5,
        "kwallet6" => return Backend::Kwallet6,
        "gnome-libsecret" => return Backend::GnomeLibsecret,
        "basic" => return Backend::BasicText,
        _ => {}
    }
    match desktop {
        Kde4 => Backend::Kwallet,
        Kde5 => Backend::Kwallet5,
        Kde6 => Backend::Kwallet6,
        Cinnamon | Deepin | Gnome | Pantheon | Ukui | Unity | Xfce => Backend::GnomeLibsecret,
        // KDE3 didn't use DBus, which our KWallet store uses.
        Kde3 | Lxqt | Other => Backend::BasicText,
    }
}

/// `--password-store=<name>` of a command line (Chromium's switches: the last one counts).
pub fn password_store_switch(args: impl IntoIterator<Item = String>) -> String {
    args.into_iter().filter_map(|arg| arg.strip_prefix("--password-store=").map(str::to_owned)).last().unwrap_or_default()
}

/// A keyring of KeyStorageLinux: `GetKey()`, the password of the app (stored first when there is
/// none). `None`: the keyring does not answer.
pub trait Keyring: Send + Sync {
    fn password(&self) -> Option<String>;
}

/// OSCryptImpl on Linux over a keyring (`None`: `basic_text`).
pub struct LinuxOsCrypt {
    keyring: Option<Arc<dyn Keyring>>,
    /// GetPasswordV11, asked once at the first use.
    v11: OnceLock<Option<[u8; posix::KEY_LENGTH]>>,
}

impl LinuxOsCrypt {
    pub fn new(keyring: Option<Arc<dyn Keyring>>) -> Self {
        Self { keyring, v11: OnceLock::new() }
    }

    /// The launcher's: the keyring the desktop and the command line choose.
    pub fn for_app(app_name: &str) -> Self {
        let env = |name: &str| std::env::var(name).ok();
        let backend = select_backend(&password_store_switch(std::env::args()), desktop_environment(&env));
        Self::new(keyring_for(backend, app_name))
    }

    fn v11(&self) -> Option<&[u8; posix::KEY_LENGTH]> {
        self.v11
            .get_or_init(|| {
                let password = self.keyring.as_ref()?.password()?;
                Some(posix::derive_key(password.as_bytes(), posix::LINUX_ITERATIONS))
            })
            .as_ref()
    }
}

impl OsCrypt for LinuxOsCrypt {
    fn is_encryption_available(&self) -> bool {
        self.v11().is_some()
    }

    fn encrypt_string(&self, plaintext: &[u8]) -> Option<Vec<u8>> {
        if plaintext.is_empty() {
            return Some(Vec::new());
        }
        // If we are able to create a V11 key (i.e. a KeyStorage was available), then we'll use
        // it. If not, we'll use V10.
        Some(match self.v11() {
            Some(key) => posix::encrypt(key, V11, plaintext),
            None => posix::encrypt(&posix::derive_key(posix::LINUX_V10_PASSWORD, posix::LINUX_ITERATIONS), V10, plaintext),
        })
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Option<Vec<u8>> {
        if ciphertext.is_empty() {
            return Some(Vec::new());
        }
        if let Some(raw) = ciphertext.strip_prefix(V10) {
            return posix::decrypt(&posix::derive_key(posix::LINUX_V10_PASSWORD, posix::LINUX_ITERATIONS), raw);
        }
        if let Some(raw) = ciphertext.strip_prefix(V11) {
            return posix::decrypt(self.v11()?, raw);
        }
        // If the prefix is not found then we'll assume we're dealing with old data saved as clear
        // text and we'll return it directly.
        Some(ciphertext.to_vec())
    }
}

#[cfg(target_os = "linux")]
fn keyring_for(backend: Backend, app_name: &str) -> Option<Arc<dyn Keyring>> {
    match backend {
        Backend::GnomeLibsecret => Some(Arc::new(secret_service::SecretServiceKeyring::new(app_name))),
        // (KWallet is not ported: see the top of this file.)
        Backend::Kwallet | Backend::Kwallet5 | Backend::Kwallet6 | Backend::BasicText => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn keyring_for(_backend: Backend, _app_name: &str) -> Option<Arc<dyn Keyring>> {
    None
}

/// key_storage_libsecret.cc over the Secret Service's D-Bus interface (what libsecret talks to).
///
/// NOT VERIFIED: never compiled or run.
///
/// The password is the secret of the item whose attribute "application" is the app's name
/// (schema "chrome_libsecret_os_crypt_password_v2", matched without its name); locked items are
/// unlocked. Without one, a new password is stored in the default collection with the label
/// "Chromium Safe Storage", the schema's name and the application attribute.
#[cfg(target_os = "linux")]
pub mod secret_service {
    use super::Keyring;
    use std::collections::HashMap;

    const SCHEMA: &str = "chrome_libsecret_os_crypt_password_v2";
    const LABEL: &str = "Chromium Safe Storage";

    pub struct SecretServiceKeyring {
        application: String,
    }

    impl SecretServiceKeyring {
        /// `app_name`: `app.getName()` (Electron gives os_crypt the app's name as its
        /// `application_name`).
        pub fn new(app_name: &str) -> Self {
            Self { application: app_name.to_owned() }
        }

        async fn get_key(&self) -> Option<String> {
            use ::secret_service::{EncryptionType, SecretService};
            // (the secret in clear on the session bus, as libsecret does when the service offers no
            // encryption: it never leaves this computer)
            let service = SecretService::connect(EncryptionType::Plain).await.ok()?;
            let attributes = HashMap::from([("application", self.application.as_str())]);
            let found = service.search_items(attributes).await.ok()?;
            if let Some(item) = found.unlocked.first() {
                return String::from_utf8(item.get_secret().await.ok()?).ok();
            }
            if let Some(item) = found.locked.first() {
                item.unlock().await.ok()?;
                return String::from_utf8(item.get_secret().await.ok()?).ok();
            }
            // AddRandomPasswordInLibsecret
            let mut random = [0u8; 16];
            getrandom::fill(&mut random).ok()?;
            let password = ppo_ipc::js::base64_encode(&random);
            let collection = service.get_default_collection().await.ok()?;
            if collection.is_locked().await.ok()? {
                collection.unlock().await.ok()?;
            }
            let stored = HashMap::from([("application", self.application.as_str()), ("xdg:schema", SCHEMA)]);
            collection.create_item(LABEL, stored, password.as_bytes(), true, "text/plain").await.ok()?;
            Some(password)
        }
    }

    impl Keyring for SecretServiceKeyring {
        fn password(&self) -> Option<String> {
            // (its own thread and runtime: this is asked from inside the launcher's runtime, and
            // os_crypt asks it synchronously)
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
                        runtime.block_on(self.get_key())
                    })
                    .join()
                    .ok()
                    .flatten()
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn the_desktop_is_read_as_chromium_reads_it() {
        use DesktopEnvironment::*;
        let cases: &[(&[(&str, &str)], DesktopEnvironment)] = &[
            (&[], Other),
            (&[("XDG_CURRENT_DESKTOP", "GNOME")], Gnome),
            (&[("XDG_CURRENT_DESKTOP", "ubuntu:GNOME")], Gnome),
            (&[("XDG_CURRENT_DESKTOP", " : KDE")], Kde4),
            (&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "5")], Kde5),
            (&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "6")], Kde6),
            (&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "7")], Kde4),
            (&[("XDG_CURRENT_DESKTOP", "Unity")], Unity),
            (&[("XDG_CURRENT_DESKTOP", "Unity"), ("DESKTOP_SESSION", "gnome-fallback-compiz")], Gnome),
            (&[("XDG_CURRENT_DESKTOP", "X-Cinnamon")], Cinnamon),
            (&[("XDG_CURRENT_DESKTOP", "Deepin")], Deepin),
            (&[("XDG_CURRENT_DESKTOP", "Pantheon")], Pantheon),
            (&[("XDG_CURRENT_DESKTOP", "XFCE")], Xfce),
            (&[("XDG_CURRENT_DESKTOP", "UKUI")], Ukui),
            (&[("XDG_CURRENT_DESKTOP", "LXQt")], Lxqt),
            // (an unknown name: the older variables decide)
            (&[("XDG_CURRENT_DESKTOP", "Hyprland")], Other),
            (&[("XDG_CURRENT_DESKTOP", "sway"), ("DESKTOP_SESSION", "mate")], Gnome),
            (&[("DESKTOP_SESSION", "gnome")], Gnome),
            (&[("DESKTOP_SESSION", "deepin")], Deepin),
            (&[("DESKTOP_SESSION", "kde-plasma")], Kde4),
            (&[("DESKTOP_SESSION", "kde")], Kde3),
            (&[("DESKTOP_SESSION", "kde"), ("KDE_SESSION_VERSION", "5")], Kde4),
            (&[("DESKTOP_SESSION", "xubuntu")], Xfce),
            (&[("DESKTOP_SESSION", "my-xfce4")], Xfce),
            (&[("DESKTOP_SESSION", "ukui")], Ukui),
            (&[("DESKTOP_SESSION", "default"), ("GNOME_DESKTOP_SESSION_ID", "x")], Gnome),
            (&[("KDE_FULL_SESSION", "true")], Kde3),
            (&[("KDE_FULL_SESSION", "true"), ("KDE_SESSION_VERSION", "5")], Kde4),
        ];
        for (env, want) in cases {
            assert_eq!(desktop_environment(&env_of(env)), *want, "{env:?}");
        }
    }

    #[test]
    fn the_keyring_is_chosen_as_chromium_chooses_it() {
        use DesktopEnvironment::*;
        assert_eq!(select_backend("", Gnome), Backend::GnomeLibsecret);
        assert_eq!(select_backend("", Xfce), Backend::GnomeLibsecret);
        assert_eq!(select_backend("", Kde5), Backend::Kwallet5);
        assert_eq!(select_backend("", Kde3), Backend::BasicText);
        assert_eq!(select_backend("", Other), Backend::BasicText);
        assert_eq!(select_backend("basic", Gnome), Backend::BasicText);
        assert_eq!(select_backend("gnome-libsecret", Other), Backend::GnomeLibsecret);
        assert_eq!(select_backend("kwallet6", Gnome), Backend::Kwallet6);
        assert_eq!(select_backend("unknown", Kde4), Backend::Kwallet);
        let args = ["brawl-online", "--password-store=kwallet", "x", "--password-store=basic"].map(String::from);
        assert_eq!(password_store_switch(args), "basic");
        assert_eq!(password_store_switch(Vec::new()), "");
    }

    struct Fixed(Option<&'static str>, Mutex<u32>);

    impl Keyring for Fixed {
        fn password(&self) -> Option<String> {
            *self.1.lock().unwrap() += 1;
            self.0.map(str::to_owned)
        }
    }

    #[test]
    fn with_a_keyring_values_are_v11_and_v10_ones_still_open() {
        let keyring = Arc::new(Fixed(Some("a keyring password"), Mutex::new(0)));
        let os = LinuxOsCrypt::new(Some(keyring.clone()));
        assert!(os.is_encryption_available());
        let sealed = os.encrypt_string(b"tok-1").unwrap();
        assert_eq!(&sealed[..3], b"v11");
        let key = posix::derive_key(b"a keyring password", 1);
        assert_eq!(posix::decrypt(&key, &sealed[3..]).as_deref(), Some(&b"tok-1"[..]));
        assert_eq!(os.decrypt_string(&sealed).as_deref(), Some(&b"tok-1"[..]));
        let v10 = posix::encrypt(&posix::derive_key(b"peanuts", 1), V10, b"old");
        assert_eq!(os.decrypt_string(&v10).as_deref(), Some(&b"old"[..]));
        assert_eq!(os.decrypt_string(b"clear text").as_deref(), Some(&b"clear text"[..]));
        assert_eq!(os.encrypt_string(b"").as_deref(), Some(&b""[..]));
        assert_eq!(os.decrypt_string(b"").as_deref(), Some(&b""[..]));
        // The keyring is asked once.
        assert_eq!(*keyring.1.lock().unwrap(), 1);
    }

    #[test]
    fn without_a_keyring_encryption_is_not_available() {
        for os in [LinuxOsCrypt::new(None), LinuxOsCrypt::new(Some(Arc::new(Fixed(None, Mutex::new(0)))))] {
            assert!(!os.is_encryption_available());
            // (os_crypt itself would use the fixed password; safeStorage refuses first)
            assert_eq!(&os.encrypt_string(b"x").unwrap()[..3], b"v10");
            let v11 = posix::encrypt(&posix::derive_key(b"a keyring password", 1), V11, b"tok");
            assert_eq!(os.decrypt_string(&v11), None);
            let storage = super::super::SafeStorage::new(Arc::new(os));
            use crate::session_store::Cipher;
            assert_eq!(
                storage.encrypt_string("tok").unwrap_err(),
                "Error while encrypting the text provided to safeStorage.encryptString. Encryption is not available."
            );
        }
    }
}
