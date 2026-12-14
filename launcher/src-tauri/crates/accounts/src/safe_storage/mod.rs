//! Electron's `safeStorage` (shell/browser/api/electron_api_safe_storage.cc over Chromium's
//! os_crypt), which the session store encrypts the session tokens with.

pub mod os_crypt;
