//! What the launcher asks of the desktop over D-Bus on Linux: a notification (libnotify's `Notify`
//! call) and "show in folder" (as Chromium's platform_util_linux.cc does it: the file manager's
//! `ShowItems`, else the portal's `OpenDirectory`, else the folder opened). Both through GIO's D-Bus, synchronously, on the caller's thread (never the
//! GTK one).

use gio::prelude::*;
use std::collections::HashMap;
use std::path::Path;

/// libnotify's own timeout (`NOTIFY_EXPIRES_DEFAULT`): the server's.
const EXPIRES_DEFAULT: i32 = -1;
/// GDBus's default for a call (25 s), which Chromium's calls use too.
const DBUS_TIMEOUT_MS: i32 = -1;

fn session_bus() -> Result<gio::DBusConnection, String> {
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).map_err(|err| err.to_string())
}

/// The desktop entry the notification names (its `desktop-entry` hint): the AppImage's own entry,
/// as electron-builder names it.
pub const DESKTOP_ENTRY: &str = "brawl-online-launcher";

/// A notification as libnotify sends it: `Notify(app_name, 0, "", title, body, [], hints, -1)`, the
/// app's name as `notify_init` was given it, `append` (or `x-canonical-append`) when the server
/// has it, and the desktop entry. When no notification server answers, the desktop portal's
/// `AddNotification` (a sandboxed session has only that).
pub fn notify(app_name: &str, title: &str, body: &str) -> Result<(), String> {
    let bus = session_bus()?;
    let capabilities: Vec<String> = bus
        .call_sync(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "GetCapabilities",
            None,
            Some(glib::VariantTy::new("(as)").unwrap()),
            gio::DBusCallFlags::NONE,
            DBUS_TIMEOUT_MS,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|reply| reply.child_value(0).get::<Vec<String>>())
        .unwrap_or_default();
    let mut hints: HashMap<String, glib::Variant> = HashMap::new();
    if capabilities.iter().any(|c| c == "append") {
        hints.insert("append".into(), "true".to_variant());
    } else if capabilities.iter().any(|c| c == "x-canonical-append") {
        hints.insert("x-canonical-append".into(), "true".to_variant());
    }
    hints.insert("desktop-entry".into(), DESKTOP_ENTRY.to_variant());
    let actions: Vec<String> = Vec::new();
    let params = (app_name, 0u32, "", title, body, actions, hints, EXPIRES_DEFAULT).to_variant();
    let sent = bus.call_sync(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "Notify",
        Some(&params),
        Some(glib::VariantTy::new("(u)").unwrap()),
        gio::DBusCallFlags::NONE,
        DBUS_TIMEOUT_MS,
        gio::Cancellable::NONE,
    );
    match sent {
        Ok(_) => Ok(()),
        Err(err) => notify_through_portal(&bus, title, body).map_err(|portal| format!("{err}; the portal: {portal}")),
    }
}

fn notify_through_portal(bus: &gio::DBusConnection, title: &str, body: &str) -> Result<(), String> {
    let mut notification: HashMap<String, glib::Variant> = HashMap::new();
    notification.insert("title".into(), title.to_variant());
    notification.insert("body".into(), body.to_variant());
    let id = format!("brawl-online-{}", std::process::id());
    bus.call_sync(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Notification",
        "AddNotification",
        Some(&(id, notification).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        DBUS_TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .map(|_| ())
    .map_err(|err| err.to_string())
}

/// A path as the `file://` URI Chromium gives the file manager (`net::FilePathToFileURL`).
pub fn file_uri(path: &Path) -> String {
    gio::File::for_path(path).uri().to_string()
}

/// "Show in folder", as Chromium's `ShowItemInFolder` does it on Linux: `org.freedesktop.FileManager1.ShowItems([uri], "")`;
/// when no file manager takes it, the portal's `OpenURI.OpenDirectory` with the file opened
/// read-only; when that fails too, the folder opened as `shell.openPath` would (`xdg-open`).
pub fn show_item_in_folder(path: &str) {
    let full = Path::new(path);
    let shown = session_bus().and_then(|bus| show_items(&bus, full).or_else(|err| open_directory_through_portal(&bus, full).map_err(|portal| format!("{err}; the portal: {portal}"))));
    if let Err(err) = shown {
        log::info!("No file manager showed {path} ({err}): its folder is opened");
        let folder = full.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(full);
        let _ = super::host_command("xdg-open").arg(folder).env("MM_NOTTTY", "1").spawn().map(|mut child| {
            std::thread::spawn(move || child.wait());
        });
    }
}

fn show_items(bus: &gio::DBusConnection, path: &Path) -> Result<(), String> {
    let uris = vec![file_uri(path)];
    bus.call_sync(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
        "ShowItems",
        Some(&(uris, "").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        DBUS_TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .map(|_| ())
    .map_err(|err| err.to_string())
}

fn open_directory_through_portal(bus: &gio::DBusConnection, path: &Path) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|err| err.to_string())?;
    let fds = gio::UnixFDList::new();
    let index = fds.append(&file).map_err(|err| err.to_string())?;
    let options: HashMap<String, glib::Variant> = HashMap::new();
    let params = glib::Variant::tuple_from_iter([
        "".to_variant(),
        glib::variant::Handle(index).to_variant(),
        options.to_variant(),
    ]);
    bus.call_with_unix_fd_list_sync(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.OpenURI",
        "OpenDirectory",
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        DBUS_TIMEOUT_MS,
        Some(&fds),
        gio::Cancellable::NONE,
    )
    .map(|_| ())
    .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_given_as_a_file_uri_with_its_characters_escaped() {
        assert_eq!(file_uri(Path::new("/home/p/Brawl Online/a é.brep")), "file:///home/p/Brawl%20Online/a%20%C3%A9.brep");
    }
}
