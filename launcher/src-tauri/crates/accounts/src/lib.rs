//! The launcher's accounts: the HTTP client of the accounts API ([`client`], over [`fetch`]), the
//! stored login sessions ([`session_store`], [`safe_storage`]) and the accounts manager
//! ([`accounts_manager`]) with its endpoints ([`setup`]; their names are in [`ipc`], as in
//! launcher/src/accounts/ipc.ts).
//!
//! # The stored sessions
//!
//! `sessions.json` in the profile folder, in the format earlier launcher versions wrote, so a
//! player who updates stays signed in: `{ "version": 1, "sessions": { "<uid>": "<token>" } }`
//! written with 2-space indents, numeric uids first in ascending order and the others in the order
//! they were added; written through `sessions.json.tmp` with mode 0600, read synchronously at
//! start. A token is `enc:` + base64 of the encrypted bytes, or `plain:` + the token.
//!
//! The tokens are encrypted as Electron's safeStorage does (Chromium's os_crypt):
//!
//! - Windows: a 32-byte key in the profile's `Local State` as `os_crypt.encrypted_key` =
//!   base64("DPAPI" + CryptProtectData's blob); values "v10" + 12-byte nonce + AES-256-GCM. When the
//!   profile has no key (or one this Windows user's DPAPI does not open) a new one is made and
//!   `Local State` written as Chromium writes it.
//! - macOS: key = PBKDF2-SHA1(Keychain password, "saltysalt", 1003 rounds), AES-128-CBC, "v10";
//!   Keychain item service "<app name> Safe Storage", account "<app name> Key", a new random
//!   password stored when there is none.
//! - Linux: the keyring is chosen by `--password-store`, else by the desktop; "v11" under PBKDF2
//!   (1 round) of the keyring's password, "v10" (the fixed password "peanuts") read, no prefix =
//!   clear text. The Secret Service (libsecret) is used; KWallet (KDE) is not supported, so there
//!   tokens are stored `plain:` and "v11" tokens stored with KWallet are not read (the player signs
//!   in again once).
//! - macOS in test mode: tokens are kept `plain:` (the test mode's mock keychain changes its key at
//!   every start).
//! - No encryption available (no key on Windows, no keyring on Linux, a refused Keychain): tokens
//!   are stored `plain:`, and an `enc:` one is not read (a warning line, no session).
//!
//! # Decided behaviours
//!
//! - A service URL variable of only slashes (`PPO_UPDATES_URL=/`) resolves to `""`: emptiness is
//!   checked before the slashes are stripped. `PPO_ACCOUNTS_URL=/` gives an accounts API of `""`
//!   while the website falls back to the default host.
//! - The `void` endpoints (`dismissCooldownNotice`, `twitchDisconnect`, `discordDisconnect`,
//!   `startSearch`, `cancelSearch`) answer `{ ok: true, value: undefined }`; `resendVerification`,
//!   `setRulesetHidden`, `deleteRulesetDraft`, `logout` and `requestPasswordReset` answer `null`.
//!   `twitchStreams` answers `undefined` (no list) when the server's body has no `streams`,
//!   `setRoomName` and `adminRenameRoom` `undefined` when it has no `name`.
//! - Two writes of `sessions.json` at once (a login while another account's 401 is forgotten) share
//!   the one `sessions.json.tmp`: the second rename can fail (ENOENT, `rename '<tmp>' -> '<file>'`)
//!   and that call answers an internal error; the file holds both changes
//!   (tests/session_race.rs).
//! - A stored token the session store cannot read (an `enc:` one where there is no cipher, an
//!   unknown encoding, a value that is no text) is kept in the file and logs a warning at every call
//!   for that account. An empty token (`plain:`) counts as no session and stays too.
//! - On Windows an `enc:` value of "v10" and 0 to 11 bytes more (shorter than "v10" and the nonce)
//!   is a value that does not decrypt: the launcher logs "Could not decrypt the stored session for
//!   <uid>; it will need a new login" and asks for a login. (Chromium's own os_crypt ends the
//!   process on such a value.)
//! - An error in a log line is written `Error: <message>`, without a stack.
//! - At start, [`AccountsManager::prefetch_at_start`] asks for the active account's record and
//!   public profile; the server gets the public user's request first (tests/prefetch_order.rs).
//!
//! # Wiring
//!
//! The app calls [`setup`] with the `AppInfo`, the environment and whether the test mode is on, and
//! once the window's app is ready, `accounts.accounts_manager.prefetch_at_start(&uid)` for the
//! active account (`accounts.activeId` of the settings, read by the app), inside the tokio runtime.
//! The user agent is `brawl-online-launcher/<version>`. Other crates take the manager's
//! `session_token`, `accounts.service_urls`, and the room calls (`mod_room`, `upload_sd_listing`,
//! `sd_listing`, `upload_room_save`, `room_save`, `rooms`); ppo-brawlback keeps its own
//! [`session_store::SessionStore`] in `brawlback-session.json` with a second
//! [`safe_storage::SafeStorage::for_app`] on the same profile (it reads the key the first one wrote).

pub mod accounts_manager;
pub mod client;
pub mod config;
pub mod fetch;
pub mod games_table;
pub mod ipc;
pub mod safe_storage;
pub mod session_store;
pub mod setup;
pub mod types;

pub use accounts_manager::AccountsManager;
pub use setup::{setup, Accounts, AccountsSetup};
pub use types::{AccountsErrorBody, AccountsResult, BugReportSent, Js};
