//! Registers the launcher for `brawlonline://` links (src/common/brawl_link.ts).
//!
//! - Windows: the NSIS installer registers it (electron-builder.json `protocols`); the launcher
//!   registers itself again on start (HKCU), which also covers a moved install.
//! - macOS: the bundle's Info.plist declares it (electron-builder `protocols`); registering on start
//!   makes this copy the handler when there are several.
//! - Linux (AppImage): nothing installs the AppImage, so the launcher writes a hidden desktop entry
//!   for the AppImage's current path (`~/.local/share/applications`) and makes it the scheme's
//!   handler with `xdg-mime`. Rewritten when the AppImage moves.
//!
//! Unpackaged and test-mode runs (development, staging builds next to a real install) don't
//! register: they would take the links away from the installed launcher.
//!
//! On Windows and macOS the registration is done as Electron 34's `app.setAsDefaultProtocolClient`
//! and `app.isDefaultProtocolClient` do it (shell/browser/browser_win.cc, browser_mac.mm), so it
//! reads and replaces the entries installed launchers wrote. The macOS bundle's Info.plist must
//! declare the scheme (`CFBundleURLTypes`): Launch Services only accepts a handler that declares it.

use ppo_common::product::{APP_ID, PRODUCT_NAME, URL_SCHEME};
use ppo_core::Scope;
use std::path::{Path, PathBuf};

const LOG: Scope = Scope::new("url-scheme");

/// The Linux desktop entry's file name.
pub fn linux_desktop_file() -> String {
    format!("{APP_ID}-links.desktop")
}

/// Quotes an Exec argument as the desktop entry spec asks.
fn quote_exec_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The hidden desktop entry that opens `brawlonline://` links with the AppImage at `app_image_path`.
pub fn linux_desktop_entry(app_image_path: &str) -> String {
    [
        "[Desktop Entry]".to_string(),
        "Type=Application".to_string(),
        format!("Name={PRODUCT_NAME}"),
        format!("Exec={} %u", quote_exec_arg(app_image_path)),
        "Terminal=false".to_string(),
        "NoDisplay=true".to_string(),
        format!("MimeType=x-scheme-handler/{URL_SCHEME};"),
        String::new(),
    ]
    .join("\n")
}

/// `xdg-mime default <desktop file> x-scheme-handler/<scheme>`; `Err` is Node's `err.message` for
/// a command that could not start or did not end with 0.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn run_xdg_mime(args: &[String]) -> Result<(), String> {
    exec_file_message("xdg-mime", args)
}

/// `execFile(program, args, (err) => ...)` as Node runs it (ppo-common's node_exec: its pipes, the
/// environment, the error's text: "spawn <program> <CODE>", "Command failed: <program> <args>\n
/// <stderr>"): `Err(err.message)`. register() runs it from the setup's thread, so it waits here.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn exec_file_message(program: &str, args: &[String]) -> Result<(), String> {
    match ppo_common::node_exec::exec_file_blocking(program, args, &ppo_common::node_exec::ExecFileOptions::default()) {
        Ok(result) => result.error.map_or(Ok(()), |err| Err(err.message)),
        Err(thrown) => Err(thrown.message),
    }
}

/// * `data_home`: `process.env.XDG_DATA_HOME || path.join(os.homedir(), ".local", "share")`
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn register_linux(app_image_path: &str, data_home: &Path, xdg_mime: &dyn Fn(&[String]) -> Result<(), String>) -> Result<(), String> {
    let dir = data_home.join("applications");
    let file = dir.join(linux_desktop_file());
    let entry = linux_desktop_entry(app_image_path);
    let current = std::fs::read_to_string(&file).ok();
    if current.as_deref() != Some(entry.as_str()) {
        ppo_common::fs_stat::create_dir_all(&dir).map_err(|err| crate::node_error::message(&err, "mkdir", &dir, None))?;
        std::fs::write(&file, &entry).map_err(|err| crate::node_error::message(&err, "open", &file, None))?;
        LOG.info(format!("Wrote {} for {app_image_path}", file.display()));
    }
    let args = ["default".to_string(), linux_desktop_file(), format!("x-scheme-handler/{URL_SCHEME}")];
    if let Err(message) = xdg_mime(&args) {
        LOG.warn(format!("xdg-mime could not register {URL_SCHEME}:// links: {message}"));
    }
    Ok(())
}

/// The command registered for a protocol on Windows: `"<exe>" "%1"`.
pub fn windows_launch_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

#[cfg(windows)]
pub mod windows {
    //! `HKEY_CURRENT_USER\Software\Classes\<protocol>`, written and read as:
    //!
    //! ```text
    //! <protocol>
    //!    (Default) = "URL:<protocol>"
    //!    URL Protocol = ""
    //!    shell\open\command
    //!       (Default) = "<exe>" "%1"
    //! ```
    use super::windows_launch_command;
    use std::path::Path;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS,
        REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle came from RegCreateKeyExW or RegOpenKeyExW and is closed once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    /// base::win::RegKey's constructor with KEY_ALL_ACCESS: the key is made when it is not there.
    fn create(path: &str) -> Option<Key> {
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: every pointer is to a live local; the path is NUL-terminated.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_ALL_ACCESS,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        (status == ERROR_SUCCESS).then_some(Key(key))
    }

    fn open(path: &str) -> Option<Key> {
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: as in `create`.
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, KEY_ALL_ACCESS, &mut key) };
        (status == ERROR_SUCCESS).then_some(Key(key))
    }

    /// RegKey::WriteValue(name, text): a REG_SZ with its closing NUL.
    fn write_value(key: &Key, name: &str, text: &str) {
        let data = wide(text);
        // SAFETY: the data pointer and its length in bytes describe `data`.
        unsafe { RegSetValueExW(key.0, wide(name).as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
    }

    /// RegKey::ReadValue(name, &string): a REG_SZ, or a REG_EXPAND_SZ with its variables expanded.
    fn read_value(key: &Key, name: &str) -> Option<String> {
        let name = wide(name);
        let (mut kind, mut size) = (0u32, 0u32);
        // SAFETY: a first call for the size, a second into a buffer of that size.
        unsafe {
            if RegQueryValueExW(key.0, name.as_ptr(), std::ptr::null(), &mut kind, std::ptr::null_mut(), &mut size) != ERROR_SUCCESS {
                return None;
            }
            if kind != REG_SZ && kind != REG_EXPAND_SZ {
                return None;
            }
            let mut buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
            let mut bytes = (buffer.len() * 2) as u32;
            if RegQueryValueExW(key.0, name.as_ptr(), std::ptr::null(), &mut kind, buffer.as_mut_ptr().cast(), &mut bytes) != ERROR_SUCCESS {
                return None;
            }
            let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
            buffer.truncate(end);
            if kind == REG_EXPAND_SZ {
                buffer.push(0);
                let mut expanded = vec![0u16; 1024];
                let length = ExpandEnvironmentStringsW(buffer.as_ptr(), expanded.as_mut_ptr(), expanded.len() as u32) as usize;
                if length == 0 || length > expanded.len() {
                    return None;
                }
                expanded.truncate(length - 1);
                buffer = expanded;
            }
            Some(String::from_utf16_lossy(&buffer))
        }
    }

    /// `app.setAsDefaultProtocolClient(protocol)` with `exe` as the launcher's executable. Answers
    /// true whether or not the registry took the values, as Electron's does (it tests the calls'
    /// results with `FAILED`, which a Win32 error code never is), so main.log's "Registered for
    /// brawlonline:// links: true" says nothing.
    pub fn set_as_default_protocol_client(protocol: &str, exe: &Path) -> bool {
        if protocol.is_empty() {
            return false;
        }
        let key_path = format!("Software\\Classes\\{protocol}");
        if let Some(key) = create(&key_path) {
            write_value(&key, "URL Protocol", "");
            write_value(&key, "", &format!("URL:{protocol}"));
        }
        if let Some(command_key) = create(&format!("{key_path}\\shell\\open\\command")) {
            write_value(&command_key, "", &windows_launch_command(exe));
        }
        true
    }

    /// `app.isDefaultProtocolClient(protocol)`: whether the command under HKCU is this executable's.
    pub fn is_default_protocol_client(protocol: &str, exe: &Path) -> bool {
        if protocol.is_empty() {
            return false;
        }
        let command_path = format!("Software\\Classes\\{protocol}\\shell\\open\\command");
        let Some(command_key) = open(&command_path) else { return false };
        // A value that cannot be read is an empty string, which no command equals.
        read_value(&command_key, "").unwrap_or_default() == windows_launch_command(exe)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    //! Launch Services, with the main bundle's identifier (the bundle's Info.plist declares the
    //! scheme: CFBundleURLTypes).
    use core_foundation::base::TCFType;
    use core_foundation::bundle::CFBundle;
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSCopyDefaultHandlerForURLScheme(scheme: CFStringRef) -> CFStringRef;
        fn LSSetDefaultHandlerForURLScheme(scheme: CFStringRef, bundle_id: CFStringRef) -> i32;
    }

    fn bundle_identifier() -> Option<String> {
        let info = CFBundle::main_bundle().info_dictionary();
        let id = info.find(CFString::from_static_string("CFBundleIdentifier"))?;
        id.downcast::<CFString>().map(|s| s.to_string())
    }

    pub fn is_default_protocol_client(protocol: &str) -> bool {
        let Some(identifier) = bundle_identifier() else { return false };
        let scheme = CFString::new(protocol);
        // SAFETY: the scheme is a live CFString; a returned string is owned by us (Copy rule).
        let handler = unsafe { LSCopyDefaultHandlerForURLScheme(scheme.as_concrete_TypeRef()) };
        if handler.is_null() {
            return false;
        }
        // SAFETY: not null, and ours to release.
        let handler = unsafe { CFString::wrap_under_create_rule(handler) }.to_string();
        // Launch Services does not keep the bundle id's case.
        handler.to_lowercase() == identifier.to_lowercase()
    }

    pub fn set_as_default_protocol_client(protocol: &str) -> bool {
        let Some(identifier) = bundle_identifier() else { return false };
        let (scheme, identifier) = (CFString::new(protocol), CFString::new(&identifier));
        // SAFETY: both are live CFStrings.
        unsafe { LSSetDefaultHandlerForURLScheme(scheme.as_concrete_TypeRef(), identifier.as_concrete_TypeRef()) == 0 }
    }
}

pub struct RegisterOptions {
    pub packaged: bool,
    pub test_mode: bool,
    /// The launcher's executable (`app.getPath("exe")`): what Windows starts for a link.
    pub exe: PathBuf,
}

/// Nobody waits for it at the start: run this on a thread of its own.
pub fn register_url_scheme(opts: &RegisterOptions) {
    if !opts.packaged || opts.test_mode {
        LOG.info(format!("Not registering {URL_SCHEME}:// links (unpackaged or test mode)"));
        return;
    }
    if let Err(message) = register(opts) {
        LOG.warn(format!("Could not register {URL_SCHEME}:// links: {message}"));
    }
}

#[allow(unused_variables)]
fn register(opts: &RegisterOptions) -> Result<(), String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(app_image) = std::env::var("APPIMAGE").ok().filter(|v| !v.is_empty()) {
            let data_home = match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
                Some(dir) => PathBuf::from(dir),
                None => crate::paths::node_home_dir().join(".local").join("share"),
            };
            register_linux(&app_image, &data_home, &run_xdg_mime)?;
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        if !windows::is_default_protocol_client(URL_SCHEME, &opts.exe) {
            let ok = windows::set_as_default_protocol_client(URL_SCHEME, &opts.exe);
            LOG.info(format!("Registered for {URL_SCHEME}:// links: {ok}"));
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        if !mac::is_default_protocol_client(URL_SCHEME) {
            let ok = mac::set_as_default_protocol_client(URL_SCHEME);
            LOG.info(format!("Registered for {URL_SCHEME}:// links: {ok}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_desktop_entry_that_opens_links_with_the_appimage() {
        let entry = linux_desktop_entry("/home/deck/Apps/Brawl \"Online\" $1.AppImage");
        // The desktop entry spec's quoting: `"`, `$`, backquote and backslash get a backslash.
        let exec = r#"Exec="/home/deck/Apps/Brawl \"Online\" \$1.AppImage" %u"#;
        assert!(entry.contains(&format!("{exec}\n")));
        assert!(entry.contains("MimeType=x-scheme-handler/brawlonline;\n"));
        assert!(entry.contains("NoDisplay=true\n"));
        assert!(entry.starts_with("[Desktop Entry]\n"));
    }

    #[test]
    fn the_desktop_entry_is_the_recorded_one_byte_for_byte() {
        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/url_scheme.json")).unwrap();
        assert_eq!(linux_desktop_file(), golden["desktopFile"].as_str().unwrap());
        let cases = golden["entries"].as_array().unwrap();
        assert!(cases.len() >= 8);
        for case in cases {
            assert_eq!(linux_desktop_entry(case["input"].as_str().unwrap()), case["output"].as_str().unwrap());
        }
    }

    /// xdg-mime run as Node's execFile runs it, with stand-ins (shell scripts) for it.
    #[cfg(unix)]
    #[test]
    fn xdg_mime_is_run_as_nodes_exec_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_support::scratch("url-scheme-xdg-mime");
        let program = |name: &str, body: &str| {
            let file = dir.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file.to_string_lossy().into_owned()
        };
        let args: Vec<String> = vec!["default".into(), linux_desktop_file(), format!("x-scheme-handler/{URL_SCHEME}")];
        let seen = dir.join("seen");
        let ok = program("ok", &format!("printf '%s|' \"$@\" > '{}'", seen.display()));
        assert_eq!(exec_file_message(&ok, &args), Ok(()));
        assert_eq!(std::fs::read_to_string(&seen).unwrap(), format!("default|{}|x-scheme-handler/{URL_SCHEME}|", linux_desktop_file()));
        let failed = program("failed", "echo 'xdg-mime: no method available' >&2; exit 3");
        assert_eq!(
            exec_file_message(&failed, &args),
            Err(format!("Command failed: {failed} {}\nxdg-mime: no method available\n", args.join(" ")))
        );
        let missing = dir.join("missing").to_string_lossy().into_owned();
        assert_eq!(exec_file_message(&missing, &args), Err(format!("spawn {missing} ENOENT")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn linux_writes_the_entry_once_and_asks_xdg_mime_each_time() {
        let data_home = crate::test_support::scratch("url-scheme-linux");
        let calls = std::cell::RefCell::new(Vec::<Vec<String>>::new());
        let xdg_mime = |args: &[String]| {
            calls.borrow_mut().push(args.to_vec());
            Ok(())
        };
        let file = data_home.join("applications").join("net.brawlonline.launcher-links.desktop");

        register_linux("/apps/BrawlOnline.AppImage", &data_home, &xdg_mime).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), linux_desktop_entry("/apps/BrawlOnline.AppImage"));
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        register_linux("/apps/BrawlOnline.AppImage", &data_home, &xdg_mime).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), written);
        // The AppImage moved: the entry is written again.
        register_linux("/other/BrawlOnline.AppImage", &data_home, &xdg_mime).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), linux_desktop_entry("/other/BrawlOnline.AppImage"));
        // A failing xdg-mime is a warning, not an error.
        register_linux("/other/BrawlOnline.AppImage", &data_home, &|_| Err("spawn xdg-mime ENOENT".into())).unwrap();

        let calls = calls.into_inner();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0], ["default", "net.brawlonline.launcher-links.desktop", "x-scheme-handler/brawlonline"]);
        let _ = std::fs::remove_dir_all(&data_home);
    }

    #[test]
    fn the_windows_command_is_the_executable_and_the_link() {
        assert_eq!(
            windows_launch_command(Path::new(r"C:\Program Files\Brawl Online\Brawl Online.exe")),
            r#""C:\Program Files\Brawl Online\Brawl Online.exe" "%1""#
        );
    }
}
