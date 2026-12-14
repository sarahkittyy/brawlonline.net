//! WebView2 told to be the window Electron's was (Windows). What Tauri and wry leave at a
//! browser's defaults is set here: the schemes the page is served from, the browser's own keys,
//! menus and prompts, and what the page is allowed. See ../PORT_NOTES.md for each behaviour and how
//! it was compared with the Electron launcher.

use crate::host::{AppSettings, Host};
use crate::protocols::{self, APP_HOST, APP_SCHEME, GAME_ASSET_SCHEME};
use anyhow::{anyhow, Context, Result};
use std::sync::{mpsc, Arc};
use tauri::{Manager, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, CallDevToolsProtocolMethodCompletedHandler, ContainsFullScreenElementChangedEventHandler, CoreWebView2CustomSchemeRegistration,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler, PermissionRequestedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::SHCreateMemStream;

type EventRegistrationToken = i64;

/// main/hang_watch.ts JS_CALL_STACKS_FEATURE, which main.ts switches on in Chromium.
const JS_CALL_STACKS_FEATURE: &str = "DocumentPolicyIncludeJSCallStacksInCrashReports";

/// The browser's command line. Giving any replaces wry's own, so those are kept: no "mini menu"
/// over selected text, no PDF toolbar, no SmartScreen lookups of what the page loads.
fn browser_arguments(host: &Host, settings: &AppSettings) -> String {
    let mut args = vec![
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection".to_string(),
        // Electron plays a page's sounds whether or not the player has clicked in it yet (the chat
        // and invite sounds of a launcher left in the background); a browser waits for a click.
        "--autoplay-policy=no-user-gesture-required".to_string(),
        format!("--enable-features={JS_CALL_STACKS_FEATURE}"),
    ];
    if let Some(port) = host.env.remote_debugging_port {
        args.push(format!("--remote-debugging-port={port}"));
    }
    // Settings > Advanced > Hardware Acceleration (main.ts `app.disableHardwareAcceleration()`).
    if !settings.hardware_acceleration {
        args.push("--disable-gpu".to_string());
        log::warn!("Hardware acceleration is off (Settings > Advanced)");
    }
    // Extra switches for a test run (text rendering comparisons: PORT_NOTES.md).
    if let Ok(extra) = std::env::var("PPO_WEBVIEW_ARGS") {
        if !host.env.packaged && !extra.trim().is_empty() {
            args.push(extra);
        }
    }
    args.join(" ")
}

/// The system's display language ("en-US"), which Chromium takes as the page's (as wry does).
fn system_language() -> String {
    let mut name = [0u16; MAX_LOCALE_NAME as usize];
    let len = unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES) };
    String::from_utf16_lossy(&name[..(len.max(1) - 1) as usize])
}

/// The WebView2 environment of the launcher's windows. Made here, not by wry, for the one thing
/// wry's cannot do: app:// and game-asset:// registered as schemes of their own
/// (main/app_scheme.ts APP_SCHEME_PRIVILEGES, game_assets/protocol.ts GAME_ASSET_SCHEME_PRIVILEGES),
/// so the page's address, its storage's origin and the asset URLs it builds are Electron's.
pub fn environment(host: &Host, settings: &AppSettings) -> Result<ICoreWebView2Environment> {
    let data_directory = host.env.user_data_dir.join("webview");
    let options = CoreWebView2EnvironmentOptions::default();
    let (tx, rx) = mpsc::channel();
    unsafe {
        // The first window is not made yet, so nothing has set this thread up for COM (wry does the same).
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        options.set_additional_browser_arguments(browser_arguments(host, settings));
        options.set_language(system_language());
        let page_origin = format!("{APP_SCHEME}://{APP_HOST}");
        let schemes = [APP_SCHEME, GAME_ASSET_SCHEME]
            .into_iter()
            .map(|name| {
                let scheme = CoreWebView2CustomSchemeRegistration::new(name.to_string());
                // `standard: true, secure: true`: a host and a path, and a secure context.
                scheme.set_has_authority_component(true);
                scheme.set_treat_as_secure(true);
                // Only the launcher's own page asks for these (`supportFetchAPI`, `corsEnabled`).
                scheme.set_allowed_origins(vec![page_origin.clone()]);
                Some(ICoreWebView2CustomSchemeRegistration::from(scheme))
            })
            .collect();
        options.set_scheme_registrations(schemes);
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data_directory.as_os_str()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |error, environment| {
                let result = error.and_then(|()| environment.ok_or_else(|| windows::core::Error::from(E_POINTER)));
                let _ = tx.send(result);
                Ok(())
            })),
        )
        .context("WebView2 is not installed or did not start")?;
    }
    webview2_com::wait_with_pump(rx)
        .map_err(|err| anyhow!("the WebView2 environment: {err}"))?
        .context("the WebView2 environment")
}

/// Sets the window's web view up and loads the page. The window was built at about:blank: what is
/// set here holds from the page's first request on.
pub fn attach(window: &WebviewWindow, host: Arc<Host>, page: String) -> Result<()> {
    let for_events = window.clone();
    window
        .with_webview(move |webview| {
            let result = (|| -> Result<()> {
                let controller = webview.controller();
                let core = unsafe { controller.CoreWebView2()? };
                let environment = webview.environment();
                unsafe {
                    apply_settings(&core, &host)?;
                    serve_schemes(&core, &environment, host.clone())?;
                    allow_permissions(&core)?;
                    name_as_electron(&core, &host, &for_events)?;
                    follow_page_requests(&core, &for_events)?;
                    core.Navigate(&HSTRING::from(page.as_str()))?;
                }
                Ok(())
            })();
            if let Err(err) = result {
                log::error!("The web view could not be set up: {err:#}");
                eprintln!("The web view could not be set up: {err:#}");
            }
        })
        .context("the web view")
}

/// The browser features Electron's window does not have, off.
unsafe fn apply_settings(core: &ICoreWebView2, host: &Host) -> Result<()> {
    let settings = core.Settings()?;
    // No menu on a right click: Electron shows none unless the app builds one, and the launcher
    // builds one in development only ("Inspect element", menu.ts): see `development_menu`.
    settings.SetAreDefaultContextMenusEnabled(host.env.development)?;
    // Developer tools exist in development only (electron-debug's F12 and Ctrl+Shift+I, the View
    // menu's item). The debugging port of a test run does not need them.
    settings.SetAreDevToolsEnabled(host.env.development)?;
    // No link address shown at the window's edge when a link is pointed at.
    settings.SetIsStatusBarEnabled(false)?;
    // Ctrl+wheel and Ctrl+plus/minus/0 change the Interface Size setting (interface_zoom.rs), not
    // the browser's own zoom.
    settings.SetIsZoomControlEnabled(false)?;
    // A page that fails to load leaves the window empty, without Edge's error page.
    settings.SetIsBuiltInErrorPageEnabled(false)?;
    settings.SetAreHostObjectsAllowed(false)?;
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
        // F5/Ctrl+R (reload), Ctrl+P (print), Ctrl+F/F3 (find), Ctrl+J, Ctrl+U, Ctrl+G, F7 (caret
        // browsing), F12, Alt+Left/Right and the mouse's back and forward buttons: none of them
        // does anything in Electron's window. Editing keys (Ctrl+C/V/X/A/Z/Y) are not among these.
        settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
        // No remembered form entries under inputs, no "save password?".
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings5>() {
        settings.SetIsPinchZoomEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
        settings.SetIsSwipeNavigationEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings8>() {
        // No SmartScreen check of the addresses the page loads.
        settings.SetIsReputationCheckingRequired(false)?;
    }
    Ok(())
}

/// Answers app://launcher/ and game-asset://cache/ (protocols.rs), where Electron's
/// `protocol.handle` did.
unsafe fn serve_schemes(core: &ICoreWebView2, environment: &ICoreWebView2Environment, host: Arc<Host>) -> Result<()> {
    for scheme in [APP_SCHEME, GAME_ASSET_SCHEME] {
        let filter = HSTRING::from(format!("{scheme}://*"));
        // Workers and frames too, where the web view is new enough to tell them apart.
        match core.cast::<ICoreWebView2_22>() {
            Ok(core) => core.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &filter,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => core.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
        }
    }
    let environment = environment.clone();
    let mut token = EventRegistrationToken::default();
    core.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut uri = PWSTR::null();
            args.Request()?.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            // Not one of the two schemes (Tauri's own http://<name>.localhost/ ones): wry answers.
            let Ok(url) = tauri::Url::parse(&uri) else { return Ok(()) };
            let Some(served) = protocols::serve(&host, url.scheme(), url.host_str(), url.path()) else { return Ok(()) };
            let headers: String = served.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
            let body = SHCreateMemStream(Some(&served.body));
            let response = environment.CreateWebResourceResponse(
                body.as_ref(),
                i32::from(served.status),
                &HSTRING::from(served.reason),
                &HSTRING::from(headers),
            )?;
            args.SetResponse(&response)
        })),
        &mut token,
    )?;
    Ok(())
}

/// Electron grants a page every permission it asks for unless the app installs a handler, and the
/// launcher installs none: no prompt is ever shown. (What Electron also does and this cannot: a
/// page that asks first, with `navigator.permissions.query` or `Notification.permission`, is told
/// "granted" there and "prompt" here. WebView2 keeps such answers per http(s) origin only:
/// `SetPermissionState` fails for app://launcher. The launcher's page never asks.)
unsafe fn allow_permissions(core: &ICoreWebView2) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    core.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(|_, args| {
            let Some(args) = args else { return Ok(()) };
            args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)
        })),
        &mut token,
    )?;
    Ok(())
}

/// The page names itself to servers as the Electron launcher's did. The `User-Agent` is the
/// window's (window.rs `user_agent`); this adds what a setting cannot reach: the `Sec-CH-UA`
/// brands (WebView2's own name Microsoft Edge and WebView2) and `Accept-Language` with
/// `navigator.languages` (Electron: the app's one locale; WebView2 adds the bare language).
unsafe fn name_as_electron(core: &ICoreWebView2, host: &Host, window: &WebviewWindow) -> Result<()> {
    let version = window.app_handle().package_info().version.to_string();
    let chrome = crate::window::ELECTRON_CHROME_VERSION;
    let major = chrome.split('.').next().unwrap_or(chrome);
    // Chromium 132's brand list: its own name and that version's "not a brand" entry.
    let brands = |full: bool| {
        serde_json::json!([
            { "brand": "Not A(Brand", "version": if full { "8.0.0.0" } else { "8" } },
            { "brand": "Chromium", "version": if full { chrome } else { major } },
        ])
    };
    let params = serde_json::json!({
        "userAgent": crate::window::user_agent(&host.env.app_name(), &version),
        "acceptLanguage": chromium_locale(&system_language()),
        "platform": "Win32",
        "userAgentMetadata": {
            "brands": brands(false),
            "fullVersionList": brands(true),
            "fullVersion": chrome,
            "platform": "Windows",
            "platformVersion": windows_platform_version(),
            "architecture": if cfg!(target_arch = "aarch64") { "arm" } else { "x86" },
            "model": "",
            "mobile": false,
            "bitness": "64",
            "wow64": false,
        },
    });
    core.CallDevToolsProtocolMethod(
        &HSTRING::from("Emulation.setUserAgentOverride"),
        &HSTRING::from(params.to_string()),
        &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| {
            if let Err(err) = result {
                log::warn!("The page's user agent hints could not be set: {err}");
            }
            Ok(())
        })),
    )?;
    Ok(())
}

/// `Sec-CH-UA-Platform-Version` as Chromium works it out on Windows: the version of the
/// UniversalApiContract, which goes with the Windows build.
fn windows_platform_version() -> &'static str {
    let build = windows_version::OsVersion::current().build;
    match build {
        26100.. => "19.0.0",
        22621.. => "15.0.0",
        22000.. => "14.0.0",
        19044.. => "10.0.0",
        19041.. => "8.0.0",
        _ => "0.0.0",
    }
}

/// The locale Chromium runs in for a system language (ui/base/l10n `CheckAndResolveLocale`): the
/// one Electron's `app.getLocale()` answers, and so the page's language under Electron.
pub fn chromium_locale(system: &str) -> String {
    const LOCALES: &[&str] = &[
        "af", "am", "ar", "bg", "bn", "ca", "cs", "da", "de", "el", "en-GB", "en-US", "es", "es-419", "et", "fa", "fi",
        "fil", "fr", "gu", "he", "hi", "hr", "hu", "id", "it", "ja", "kn", "ko", "lt", "lv", "ml", "mr", "ms", "nb",
        "nl", "pl", "pt-BR", "pt-PT", "ro", "ru", "sk", "sl", "sr", "sv", "sw", "ta", "te", "th", "tr", "uk", "ur",
        "vi", "zh-CN", "zh-TW",
    ];
    if LOCALES.contains(&system) {
        return system.to_string();
    }
    let mut parts = system.split('-');
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    let rest: Vec<String> = parts.map(|p| p.to_ascii_uppercase()).collect();
    let region = rest.last().cloned().unwrap_or_default();
    let resolved = match language.as_str() {
        "es" if !region.is_empty() && region != "ES" => "es-419",
        "pt" if region == "BR" || region.is_empty() => "pt-BR",
        "pt" => "pt-PT",
        "zh" if rest.iter().any(|p| matches!(p.as_str(), "TW" | "HK" | "MO" | "HANT")) => "zh-TW",
        "zh" => "zh-CN",
        "en" if matches!(region.as_str(), "AU" | "CA" | "GB" | "IN" | "NZ" | "ZA") => "en-GB",
        "en" => "en-US",
        "no" | "nn" => "nb",
        "tl" => "fil",
        "iw" => "he",
        other => LOCALES.iter().copied().find(|l| *l == other).unwrap_or("en-US"),
    };
    resolved.to_string()
}

/// What the page can ask of its window: `window.close()` closes it, and an element made
/// fullscreen makes the window fullscreen, as in Electron.
unsafe fn follow_page_requests(core: &ICoreWebView2, window: &WebviewWindow) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    let closing = window.clone();
    core.add_WindowCloseRequested(
        &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            let _ = closing.close();
            Ok(())
        })),
        &mut token,
    )?;
    let filling = window.clone();
    core.add_ContainsFullScreenElementChanged(
        &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |core, _| {
            let Some(core) = core else { return Ok(()) };
            let mut contains = BOOL::default();
            core.ContainsFullScreenElement(&mut contains)?;
            let _ = filling.set_fullscreen(contains.as_bool());
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::chromium_locale;

    #[test]
    fn a_system_language_is_the_locale_chromium_has_for_it() {
        for (system, locale) in [
            ("en-US", "en-US"),
            ("en-GB", "en-GB"),
            ("en-AU", "en-GB"),
            ("en-SE", "en-US"),
            ("de-DE", "de"),
            ("de-AT", "de"),
            ("es-ES", "es"),
            ("es-MX", "es-419"),
            ("pt-BR", "pt-BR"),
            ("pt-PT", "pt-PT"),
            ("zh-Hans-CN", "zh-CN"),
            ("zh-Hant-HK", "zh-TW"),
            ("ja-JP", "ja"),
            ("nn-NO", "nb"),
            ("xx-YY", "en-US"),
        ] {
            assert_eq!(chromium_locale(system), locale, "{system}");
        }
    }
}
