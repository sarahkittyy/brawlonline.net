//! Electron's `new Notification({ title, body }).show()`, which electron-updater's
//! `checkForUpdatesAndNotify` shows once an update is downloaded (`ppo-main`'s
//! `EngineApp::show_notification`).
//!
//! Windows: a toast as Electron's windows_toast_notification.cc makes it: the ToastText02
//! template (title, then body; ToastText01 with the one text when the other is empty), shown by
//! the notifier of the process's AppUserModelID (`app.setAppUserModelId(APP_ID)`, which
//! `ppo_platform::startup` sets). As with Electron, Windows shows it only when a Start menu
//! shortcut carries that id (the installer's). Not compared with Electron's toast on screen: the
//! XML is written from Electron's source. Linux: libnotify's D-Bus call (linux/desktop.rs);
//! macOS: Notification Center (mac/notify.rs).

/// The toast's XML.
pub fn toast_xml(title: &str, body: &str) -> String {
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;");
    if title.is_empty() || body.is_empty() {
        let text = if title.is_empty() { body } else { title };
        format!("<toast><visual><binding template=\"ToastText01\"><text id=\"1\">{}</text></binding></visual></toast>", escape(text))
    } else {
        format!(
            "<toast><visual><binding template=\"ToastText02\"><text id=\"1\">{}</text><text id=\"2\">{}</text></binding></visual></toast>",
            escape(title),
            escape(body)
        )
    }
}

/// Shows it; a failure is logged on stderr only (Electron's notification fails without a word).
pub fn show_notification(title: &str, body: &str) {
    // Linux: libnotify's call over D-Bus, as Electron's (linux/desktop.rs).
    #[cfg(target_os = "linux")]
    {
        let (title, body) = (title.to_string(), body.to_string());
        let app_name = crate::window::app().map(|(_, host)| host.env.app_name()).unwrap_or_else(|| ppo_common::product::PRODUCT_NAME.to_string());
        std::thread::spawn(move || {
            if let Err(err) = crate::linux::desktop::notify(&app_name, &title, &body) {
                log::warn!("The notification could not be shown: {err}");
            }
        });
        return;
    }
    // macOS: Notification Center (mac/notify.rs).
    #[cfg(target_os = "macos")]
    {
        if let Err(err) = crate::mac::notify::notify(title, body) {
            log::warn!("The notification could not be shown: {err}");
        }
        return;
    }
    #[allow(unreachable_code)]
    let xml = toast_xml(title, body);
    std::thread::spawn(move || {
        if let Err(err) = platform::show(&xml) {
            log::warn!("The notification could not be shown: {err}");
        }
    });
}

#[cfg(windows)]
mod platform {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    pub fn show(xml: &str) -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ppo_common::product::APP_ID))?;
        notifier.Show(&toast)
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn show(_xml: &str) -> Result<(), String> {
        Err("system notifications are not written for this system".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_has_electron_s_template_and_escaped_texts() {
        assert_eq!(
            toast_xml("A new update is ready to install", "Brawl Online version 1.2 & more <b>"),
            "<toast><visual><binding template=\"ToastText02\"><text id=\"1\">A new update is ready to install</text><text id=\"2\">Brawl Online version 1.2 &amp; more &lt;b&gt;</text></binding></visual></toast>"
        );
        assert!(toast_xml("", "only").contains("ToastText01\"><text id=\"1\">only<"));
    }
}
