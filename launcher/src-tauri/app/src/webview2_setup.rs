//! Windows: the WebView2 runtime the launcher's window is made with, installed before the window
//! when the system has none. Electron brought its own browser; WebView2 is the system's, and a
//! Windows 10 PC can be without it: never installed, or its files deleted (an Edge removal tool)
//! while EdgeUpdate's key still names a version, so Microsoft's installers (and the launcher's own
//! installer, packaging/win/installer.nsh) take it as installed and do nothing (board card,
//! 2026-12-17: a player's 0.2.57 never opened; pv 148.0.3967.96, no msedgewebview2.exe anywhere,
//! "The system cannot find the file specified. (0x80070002)").
//!
//! [`ensure`] runs before the main window. When WebView2's loader finds no runtime, a box says
//! WebView2 is installing while Microsoft's bootstrapper is downloaded and run: as the user when no
//! version is registered, or elevated (Windows' administrator prompt) after the stale registration
//! is removed when one names a version whose files are gone, the one way its installer installs
//! again. What happens goes to main.log. A WebView2 that is there and still does not start is left
//! to the window's error box (window.rs).

use ppo_common::fs_stat;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::System::Registry::{RegDeleteTreeW, RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

const LOG: ppo_core::Scope = ppo_core::Scope::new("webview2");

/// Microsoft's Evergreen bootstrapper, which downloads and installs the current runtime.
const BOOTSTRAPPER_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

/// EdgeUpdate's id of the WebView2 runtime.
const CLIENT: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

/// The box's text while WebView2 installs.
const INSTALLING: &str = "WebView2 (required) is installing...";

/// What the system has of WebView2.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    /// The version WebView2's loader finds: the runtime the window would start.
    available: Option<String>,
    /// The versions EdgeUpdate's keys name (`pv`).
    registered: Vec<String>,
    /// msedgewebview2.exe is in one of the runtime's folders.
    files: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Microsoft's bootstrapper, as the user.
    AsUser,
    /// Microsoft's bootstrapper, elevated; with `clear`, the stale registration is removed first.
    Elevated { clear: bool },
}

/// What to try next for what was found, or nothing: the runtime is there, or what is wrong with it
/// is not something an install mends (a runtime with its files that still does not start).
fn next_step(found: &Found, tried: &[Step]) -> Option<Step> {
    if found.available.is_some() {
        return None;
    }
    let tried_elevated = tried.iter().any(|step| matches!(step, Step::Elevated { .. }));
    match (found.registered.is_empty(), found.files) {
        (false, true) => None,
        // Registered with no files: the installers say it is installed until the key is gone.
        (false, false) => (!tried_elevated).then_some(Step::Elevated { clear: true }),
        (true, _) if !tried.contains(&Step::AsUser) => Some(Step::AsUser),
        (true, _) => (!tried_elevated).then_some(Step::Elevated { clear: false }),
    }
}

/// EdgeUpdate's keys of the runtime: machine-wide (32-bit view, then 64-bit) and the user's.
fn client_keys() -> [(HKEY, String); 3] {
    [
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
        (HKEY_CURRENT_USER, format!(r"Software\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
    ]
}

/// The machine-wide keys the elevated step removes (Clients and ClientState, both views).
fn machine_keys() -> Vec<String> {
    ["SOFTWARE\\WOW6432Node", "SOFTWARE"]
        .iter()
        .flat_map(|root| ["Clients", "ClientState"].map(|kind| format!(r"HKLM\{root}\Microsoft\EdgeUpdate\{kind}\{CLIENT}")))
        .collect()
}

fn registry_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: a buffer and its size in bytes.
    let read = unsafe {
        RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    };
    read.is_ok().then(|| {
        let len = (size as usize / 2).saturating_sub(1).min(buffer.len());
        String::from_utf16_lossy(&buffer[..len]).trim_end_matches('\0').to_string()
    })
}

/// The folders the runtime is installed in: machine-wide, then the user's.
fn runtime_folders() -> Vec<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| Path::new(&base).join(r"Microsoft\EdgeWebView\Application"))
        .collect()
}

fn runtime_files() -> bool {
    runtime_folders().iter().any(|folder| {
        std::fs::read_dir(folder).into_iter().flatten().flatten().any(|version| fs_stat::is_file(version.path().join("msedgewebview2.exe")))
    })
}

fn available_version() -> Option<String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString;
    let mut version = PWSTR::null();
    // SAFETY: one out value, a string the loader allocates (taken and freed by take_pwstr).
    unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) }.ok()?;
    if version.is_null() {
        return None;
    }
    Some(webview2_com::take_pwstr(version)).filter(|version| !version.is_empty())
}

fn probe() -> Found {
    let registered = client_keys()
        .iter()
        .filter_map(|(root, key)| registry_string(*root, key, "pv"))
        // EdgeUpdate's own check: no value, or 0.0.0.0, is not installed.
        .filter(|version| !version.is_empty() && version != "0.0.0.0")
        .collect();
    Found { available: available_version(), registered, files: runtime_files() }
}

/// The elevated step's command line for cmd.exe: the stale keys removed (with `clear`), then the
/// bootstrapper. cmd's exit code is the bootstrapper's.
fn elevated_parameters(setup: &Path, clear: bool) -> String {
    let mut command = String::new();
    if clear {
        for key in machine_keys() {
            command.push_str(&format!("reg delete \"{key}\" /f >nul 2>&1 & "));
        }
    }
    command.push_str(&format!("\"{}\" /silent /install", setup.display()));
    format!("/d /s /c \"{command}\"")
}

/// Runs cmd.exe elevated with `parameters` and waits for it: its exit code, or why it did not run
/// (the administrator prompt was declined: "The operation was canceled by the user.").
fn run_elevated(parameters: &str) -> Result<u32, String> {
    use windows::core::w;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let parameters = HSTRING::from(parameters);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: w!("cmd.exe"),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the texts outlive the call; the process handle is closed once waited for.
    unsafe {
        ShellExecuteExW(&mut info).map_err(|err| err.message())?;
        if info.hProcess.is_invalid() {
            return Err("no process".into());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0u32;
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        read.map_err(|err| err.message())?;
        Ok(code)
    }
}

async fn download_bootstrapper() -> Result<PathBuf, String> {
    let setup = std::env::temp_dir().join("brawl-online-webview2").join("MicrosoftEdgeWebview2Setup.exe");
    let mut options = ppo_common::download::DownloadOptions::new(BOOTSTRAPPER_URL, &setup);
    options.overwrite = true;
    ppo_common::download::download(options).await.map_err(|err| err.message.unwrap_or_else(|| format!("{:?}", err.class)))?;
    Ok(setup)
}

async fn run_step(step: Step, setup: &Path) -> Result<u32, String> {
    let setup = setup.to_path_buf();
    tokio::task::spawn_blocking(move || match step {
        Step::AsUser => std::process::Command::new(&setup)
            .args(["/silent", "/install"])
            .status()
            .map_err(|err| err.to_string())
            .map(|status| status.code().unwrap_or(-1) as u32),
        Step::Elevated { clear } => {
            if clear {
                // The user's own key needs no prompt.
                // SAFETY: a key name; a key that is not there is fine.
                let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"Software\Microsoft\EdgeUpdate\Clients\{CLIENT}"))) };
                let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"Software\Microsoft\EdgeUpdate\ClientState\{CLIENT}"))) };
            }
            run_elevated(&elevated_parameters(&setup, clear))
        }
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Installs WebView2 when its loader finds no runtime, with the box up meanwhile. False when the
/// player closed the box before it was done: the launcher then quits (the install goes on).
pub async fn ensure(app_name: &str) -> bool {
    let found = probe();
    let Some(first) = next_step(&found, &[]) else {
        if found.available.is_none() {
            LOG.warn(format!("WebView2 gives no version, with {:?} registered and its files there: not installing it", found.registered));
        }
        return true;
    };
    LOG.warn(format!(
        "WebView2 gives no version ({} registered, files {}): installing it",
        if found.registered.is_empty() { "none".to_string() } else { found.registered.join(", ") },
        if found.files { "there" } else { "missing" }
    ));
    let shared = Arc::new(Shared::default());
    let shown = show_box(app_name.to_string(), shared.clone());

    let work = tokio::spawn(async move {
        let setup = match download_bootstrapper().await {
            Ok(setup) => setup,
            Err(message) => {
                LOG.error(format!("WebView2's installer could not be downloaded: {message}"));
                return;
            }
        };
        let mut tried = Vec::new();
        let mut step = Some(first);
        while let Some(this) = step {
            match run_step(this, &setup).await {
                Ok(code) => LOG.warn(format!("WebView2's installer ({this:?}) exited with {code}")),
                Err(message) => LOG.error(format!("WebView2's installer ({this:?}) did not run: {message}")),
            }
            tried.push(this);
            let found = probe();
            match &found.available {
                Some(version) => {
                    LOG.warn(format!("WebView2 {version} is installed"));
                    break;
                }
                None => step = next_step(&found, &tried),
            }
            if step.is_none() {
                LOG.error(format!("WebView2 is still missing ({} registered, files {})", found.registered.join(", "), found.files));
            }
        }
        let _ = std::fs::remove_file(&setup);
    });
    let work_done = work.abort_handle();
    while !work_done.is_finished() {
        if shared.cancelled.load(Ordering::SeqCst) {
            LOG.warn("The box was closed while WebView2 installed: the launcher quits");
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    shared.done.store(true, Ordering::SeqCst);
    if let Some(shown) = shown {
        let _ = tokio::task::spawn_blocking(move || shown.join()).await;
    }
    true
}

#[derive(Default)]
struct Shared {
    /// The install is over: the box closes at its next tick.
    done: AtomicBool,
    /// The player closed the box first.
    cancelled: AtomicBool,
}

/// The box while WebView2 installs: the app's name as its title, [`INSTALLING`], a moving bar and
/// Cancel. On a thread of its own (the box runs its own message loop). None when the system has no
/// task dialog (the install goes on without a box).
fn show_box(title: String, shared: Arc<Shared>) -> Option<std::thread::JoinHandle<()>> {
    use crate::applog::{task_dialog_indirect, TaskDialogConfig};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;

    const TDF_ALLOW_DIALOG_CANCELLATION: u32 = 0x0008;
    const TDF_SHOW_MARQUEE_PROGRESS_BAR: u32 = 0x0400;
    const TDF_CALLBACK_TIMER: u32 = 0x0800;
    const TDCBF_CANCEL_BUTTON: u32 = 0x0008;

    let call = task_dialog_indirect()?;
    Some(std::thread::spawn(move || {
        let (title, text) = (HSTRING::from(title), HSTRING::from(INSTALLING));
        // SAFETY: the texts and `shared` outlive the box; the structure is commctrl.h's, zeroed where unused.
        unsafe {
            let mut config: TaskDialogConfig = std::mem::zeroed();
            config.size = std::mem::size_of::<TaskDialogConfig>() as u32;
            config.instance = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
            config.flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER;
            config.common_buttons = TDCBF_CANCEL_BUTTON;
            config.window_title = PCWSTR(title.as_ptr());
            config.main_instruction = PCWSTR(text.as_ptr());
            config.callback = box_events as *const std::ffi::c_void;
            config.callback_data = Arc::as_ptr(&shared) as isize;
            call(&config, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        }
        if !shared.done.load(Ordering::SeqCst) {
            shared.cancelled.store(true, Ordering::SeqCst);
        }
    }))
}

/// The box's events: the bar moves from the start; at each tick (about every 200 ms) the box
/// closes itself once the install is over.
unsafe extern "system" fn box_events(window: HWND, event: u32, _: WPARAM, _: LPARAM, data: isize) -> windows::core::HRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, SetForegroundWindow, IDCANCEL, WM_USER};
    const TDN_CREATED: u32 = 0;
    const TDN_TIMER: u32 = 4;
    const TDM_CLICK_BUTTON: u32 = WM_USER + 102;
    const TDM_SET_PROGRESS_BAR_MARQUEE: u32 = WM_USER + 107;

    // SAFETY: `data` is the Shared that show_box's thread holds while the box is up.
    let shared = unsafe { &*(data as *const Shared) };
    match event {
        TDN_CREATED => {
            // In front: the launcher has no other window yet, and a box behind the player's other
            // windows would look like a launcher that did not open.
            // SAFETY: the box's own window.
            unsafe {
                SendMessageW(window, TDM_SET_PROGRESS_BAR_MARQUEE, Some(WPARAM(1)), Some(LPARAM(30)));
                let _ = SetForegroundWindow(window);
            }
        }
        TDN_TIMER if shared.done.load(Ordering::SeqCst) => {
            // SAFETY: the box's own window.
            unsafe { SendMessageW(window, TDM_CLICK_BUTTON, Some(WPARAM(IDCANCEL.0 as usize)), Some(LPARAM(0))) };
        }
        _ => {}
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(available: Option<&str>, registered: &[&str], files: bool) -> Found {
        Found { available: available.map(String::from), registered: registered.iter().map(|v| v.to_string()).collect(), files }
    }

    #[test]
    fn a_runtime_that_starts_needs_nothing() {
        assert_eq!(next_step(&found(Some("159.0.4402.55"), &["159.0.4402.55"], true), &[]), None);
    }

    #[test]
    fn none_registered_installs_as_the_user_then_elevated() {
        let none = found(None, &[], false);
        assert_eq!(next_step(&none, &[]), Some(Step::AsUser));
        assert_eq!(next_step(&none, &[Step::AsUser]), Some(Step::Elevated { clear: false }));
        assert_eq!(next_step(&none, &[Step::AsUser, Step::Elevated { clear: false }]), None);
    }

    #[test]
    fn registered_with_its_files_gone_clears_the_key_elevated() {
        // The board card's PC: pv 148.0.3967.96, no msedgewebview2.exe.
        let stale = found(None, &["148.0.3967.96"], false);
        assert_eq!(next_step(&stale, &[]), Some(Step::Elevated { clear: true }));
        // A per-user install that left a key and no files, too.
        assert_eq!(next_step(&stale, &[Step::AsUser]), Some(Step::Elevated { clear: true }));
        assert_eq!(next_step(&stale, &[Step::Elevated { clear: true }]), None);
    }

    #[test]
    fn a_runtime_with_its_files_that_does_not_start_is_not_installed_again() {
        assert_eq!(next_step(&found(None, &["159.0.4402.55"], true), &[]), None);
    }

    #[test]
    fn the_elevated_command_removes_the_machine_keys_then_installs() {
        let setup = Path::new(r"C:\Temp\brawl-online-webview2\MicrosoftEdgeWebview2Setup.exe");
        assert_eq!(elevated_parameters(setup, false), r#"/d /s /c ""C:\Temp\brawl-online-webview2\MicrosoftEdgeWebview2Setup.exe" /silent /install""#);
        let clear = elevated_parameters(setup, true);
        assert!(clear.starts_with(r#"/d /s /c "reg delete "HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" /f >nul 2>&1 & "#));
        assert_eq!(clear.matches("reg delete").count(), 4);
        assert!(clear.contains(r"HKLM\SOFTWARE\Microsoft\EdgeUpdate\ClientState\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"));
        assert!(clear.ends_with(r#"& "C:\Temp\brawl-online-webview2\MicrosoftEdgeWebview2Setup.exe" /silent /install""#));
    }

    #[test]
    fn this_computer_has_a_runtime_that_starts() {
        // The machines the tests run on have WebView2: the probe sees it as the window does.
        let found = probe();
        assert!(found.available.is_some(), "{found:?}");
        assert!(found.files, "{found:?}");
        assert_eq!(next_step(&found, &[]), None);
    }
}
