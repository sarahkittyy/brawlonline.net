//! The launcher's dialogs on Linux, on GTK's thread: the message box (a GtkMessageDialog with the
//! buttons' own labels, as Chromium's message_box_gtk.cc makes it) and the file dialogs (the
//! desktop portal's chooser where the portal has one, through a GtkFileChooserNative, since
//! `linux::prepare` sets GTK_USE_PORTAL; GTK's own dialog elsewhere, [`show_chooser`]).

use crate::host::message_box::MessageBox;
use gtk::prelude::*;
use std::path::Path;

/// message_box_gtk.cc `TranslateToStock`: the common labels in any letter case are GTK's own, with
/// their keyboard letter.
pub fn button_label(label: &str) -> String {
    match label.to_ascii_lowercase().as_str() {
        "cancel" => "_Cancel".to_string(),
        "no" => "_No".to_string(),
        "ok" => "_OK".to_string(),
        "yes" => "_Yes".to_string(),
        _ => label.to_string(),
    }
}

/// The message box: the index of the button pressed, `cancel_id` when the box was closed.
pub async fn message_box(options: MessageBox, owned: bool) -> u32 {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let cancel_id = options.cancel_id;
    glib::MainContext::default().invoke(move || {
        let kind = match options.kind.as_str() {
            "info" => gtk::MessageType::Info,
            "warning" => gtk::MessageType::Warning,
            "question" => gtk::MessageType::Question,
            "error" => gtk::MessageType::Error,
            _ => gtk::MessageType::Other,
        };
        let parent = if owned { main_gtk_window() } else { None };
        let dialog = gtk::MessageDialog::new(parent.as_ref(), gtk::DialogFlags::MODAL, kind, gtk::ButtonsType::None, &options.message);
        if !options.detail.is_empty() {
            dialog.set_secondary_text(Some(&options.detail));
        }
        if let Some(title) = options.title.as_deref().filter(|title| !title.is_empty()) {
            dialog.set_title(title);
        }
        if options.buttons.is_empty() {
            dialog.add_button("_OK", gtk::ResponseType::Other(0));
        }
        for (index, label) in options.buttons.iter().enumerate() {
            dialog.add_button(&button_label(label), gtk::ResponseType::Other(index as u16));
        }
        dialog.set_default_response(gtk::ResponseType::Other(options.default_id as u16));
        let tx = std::cell::Cell::new(Some(tx));
        dialog.connect_response(move |dialog, response| {
            let answer = match response {
                gtk::ResponseType::Other(index) => u32::from(index),
                _ => cancel_id,
            };
            if let Some(tx) = tx.take() {
                let _ = tx.send(answer);
            }
            dialog.close();
        });
        dialog.show_all();
    });
    rx.await.unwrap_or(cancel_id)
}

/// The launcher's main window as GTK has it.
pub fn main_gtk_window() -> Option<gtk::Window> {
    let (app, _) = crate::window::app()?;
    crate::window::main_window(app)?.gtk_window().ok().map(|window| window.upcast())
}

/// What the open dialog is asked for (dialog.rs `OpenDialogOptions`).
pub struct OpenRequest {
    pub title: Option<String>,
    pub default_path: Option<String>,
    pub button_label: Option<String>,
    pub filters: Vec<(String, Vec<String>)>,
    pub directory: bool,
    pub multiple: bool,
    pub show_hidden: bool,
}

/// The open dialog: the chosen paths, none when cancelled.
pub async fn open_dialog(request: OpenRequest) -> Vec<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    glib::MainContext::default().invoke(move || {
        let action = if request.directory { gtk::FileChooserAction::SelectFolder } else { gtk::FileChooserAction::Open };
        let (title, button_label) = (request.title.clone(), request.button_label.clone());
        let set_up = move |chooser: &gtk::FileChooser| {
            chooser.set_select_multiple(request.multiple);
            chooser.set_show_hidden(request.show_hidden);
            add_filters(chooser, &request.filters);
            if let Some(default_path) = request.default_path.as_deref().filter(|p| !p.is_empty()) {
                let path = Path::new(default_path);
                if path.is_dir() {
                    let _ = chooser.set_current_folder(path);
                } else if path.exists() {
                    let _ = chooser.set_filename(path);
                } else if let Some(folder) = path.parent().filter(|p| p.is_dir()) {
                    let _ = chooser.set_current_folder(folder);
                }
            }
        };
        glib::MainContext::default().spawn_local(async move {
            show_chooser(title.as_deref(), action, button_label.as_deref(), set_up, tx).await;
        });
    });
    rx.await.unwrap_or_default()
}

/// The dialog of the page's `<input type="file">` (webview.rs `follow_picks`): the chosen paths, none when cancelled.
/// `before`: the file the input has. On GTK's thread.
pub async fn pick_files(multiple: bool, filter: Option<gtk::FileFilter>, before: Option<String>) -> Vec<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // (WebKit's own title for it, in the system's language.)
    let title = glib::dgettext(Some("WebKitGTK-4.1"), if multiple { "Select Files" } else { "Select File" });
    let set_up = move |chooser: &gtk::FileChooser| {
        chooser.set_select_multiple(multiple);
        if let Some(filter) = filter {
            chooser.set_filter(&filter);
        }
        if let Some(before) = before {
            let _ = chooser.set_filename(before);
        }
    };
    show_chooser(Some(&title), gtk::FileChooserAction::Open, None, set_up, tx).await;
    rx.await.unwrap_or_default()
}

/// The save dialog: the chosen path, None when cancelled. Asks before writing over a file
/// (`do_overwrite_confirmation`, as Windows' dialog does with `FOS_OVERWRITEPROMPT`).
pub async fn save_dialog(options: &ppo_main::setup::SaveDialogOptions, title: Option<&str>) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (default_path, filters, title) = (options.default_path.clone(), options.filters.clone(), title.map(str::to_string));
    glib::MainContext::default().invoke(move || {
        let set_up = move |chooser: &gtk::FileChooser| {
            chooser.set_do_overwrite_confirmation(true);
            add_filters(chooser, &filters);
            let path = Path::new(&default_path);
            if let Some(folder) = path.parent().filter(|p| p.is_absolute() && p.is_dir()) {
                let _ = chooser.set_current_folder(folder);
            }
            if let Some(name) = path.file_name() {
                chooser.set_current_name(&name.to_string_lossy());
            }
        };
        glib::MainContext::default().spawn_local(async move {
            show_chooser(title.as_deref(), gtk::FileChooserAction::Save, None, set_up, tx).await;
        });
    });
    rx.await.ok().and_then(|paths: Vec<String>| paths.into_iter().next())
}

fn add_filters(chooser: &gtk::FileChooser, filters: &[(String, Vec<String>)]) {
    for (name, extensions) in filters {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(name));
        for extension in extensions {
            // "*" is every file; others are case-insensitive endings.
            if extension == "*" {
                filter.add_pattern("*");
            } else {
                let pattern: String = extension.chars().map(|c| if c.is_alphabetic() { format!("[{}{}]", c.to_lowercase(), c.to_uppercase()) } else { c.to_string() }).collect();
                filter.add_pattern(&format!("*.{pattern}"));
            }
        }
        chooser.add_filter(filter);
    }
}

/// How long the portal may take to say whether it has a file chooser (the first question of a
/// session starts it).
const PORTAL_TIMEOUT_MS: i32 = 3000;

/// Whether the desktop portal has a file chooser; why not when it has none. No portal may run, and
/// one that runs offers choosers only with a backend that has them for this desktop
/// (xdg-desktop-portal-gtk, -kde, -gnome), which can be missing or fail to start.
async fn portal_file_chooser() -> Result<(), glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    bus.call_future(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&("org.freedesktop.portal.FileChooser", "version").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        PORTAL_TIMEOUT_MS,
    )
    .await
    .map(|_| ())
}

/// Shows a file dialog, set up by `set_up`, and sends the paths chosen in it (none when cancelled)
/// once it is answered. On GTK's thread.
///
/// The portal is asked first whether it has a file chooser: GtkFileChooserNative (3.24) does not ask
/// before opening or saving a file, and when the portal refuses the call it shows no dialog and never
/// answers, so Select did nothing at all (bug report #1153, Gentoo, XFCE on X11).
async fn show_chooser(title: Option<&str>, action: gtk::FileChooserAction, button_label: Option<&str>, set_up: impl FnOnce(&gtk::FileChooser), tx: tokio::sync::oneshot::Sender<Vec<String>>) {
    let paths_of = |chooser: &gtk::FileChooser| -> Vec<String> { chooser.filenames().into_iter().map(|p| p.to_string_lossy().into_owned()).collect() };
    let parent = main_gtk_window();
    let tx = std::cell::Cell::new(Some(tx));
    let answer = move |paths: Vec<String>| {
        if let Some(tx) = tx.take() {
            let _ = tx.send(paths);
        }
    };
    let Err(err) = portal_file_chooser().await else {
        let dialog = gtk::FileChooserNative::new(title, parent.as_ref(), action, button_label, None);
        set_up(dialog.upcast_ref());
        // The native dialog is not owned by GTK while it shows: its handler keeps it until its answer.
        let keep = std::cell::RefCell::new(Some(dialog.clone()));
        dialog.connect_response(move |dialog, response| {
            answer(if response == gtk::ResponseType::Accept { paths_of(dialog.upcast_ref()) } else { Vec::new() });
            dialog.destroy();
            keep.borrow_mut().take();
        });
        dialog.show();
        return;
    };
    log::info!("The desktop portal has no file chooser ({err}): GTK's own dialog is shown");
    let dialog = gtk::FileChooserDialog::new(title, parent.as_ref(), action);
    // The buttons GtkFileChooserNative gives the dialog when it shows this one itself.
    dialog.add_button("_Cancel", gtk::ResponseType::Cancel);
    dialog.add_button(button_label.unwrap_or(if action == gtk::FileChooserAction::Save { "_Save" } else { "_Open" }), gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Accept);
    set_up(dialog.upcast_ref());
    dialog.connect_response(move |dialog, response| {
        answer(if response == gtk::ResponseType::Accept { paths_of(dialog.upcast_ref()) } else { Vec::new() });
        // SAFETY: the dialog is this function's own, and nothing uses it after its answer.
        unsafe { dialog.destroy() };
    });
    dialog.show_all();
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_labels_are_gtk_s_own() {
        assert_eq!(button_label("Cancel"), "_Cancel");
        assert_eq!(button_label("OK"), "_OK");
        assert_eq!(button_label("yes"), "_Yes");
        assert_eq!(button_label("Adopt"), "Adopt");
    }
}
