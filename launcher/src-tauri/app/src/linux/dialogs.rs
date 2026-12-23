//! The launcher's dialogs on Linux, on GTK's thread: the message box (a GtkMessageDialog with the
//! buttons' own labels, as Chromium's message_box_gtk.cc makes it) and the file dialogs (a
//! GtkFileChooserNative, which uses the desktop portal's chooser where there is one, since
//! `linux::prepare` sets GTK_USE_PORTAL, and GTK's own dialog elsewhere).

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
        let parent = main_gtk_window();
        let dialog = gtk::FileChooserNative::new(request.title.as_deref(), parent.as_ref(), action, request.button_label.as_deref(), None);
        dialog.set_select_multiple(request.multiple);
        dialog.set_show_hidden(request.show_hidden);
        add_filters(&dialog, &request.filters);
        if let Some(default_path) = request.default_path.as_deref().filter(|p| !p.is_empty()) {
            let path = Path::new(default_path);
            if path.is_dir() {
                let _ = dialog.set_current_folder(path);
            } else if path.exists() {
                let _ = dialog.set_filename(path);
            } else if let Some(folder) = path.parent().filter(|p| p.is_dir()) {
                let _ = dialog.set_current_folder(folder);
            }
        }
        run_native(dialog, tx, |dialog| dialog.filenames().into_iter().map(|p| p.to_string_lossy().into_owned()).collect());
    });
    rx.await.unwrap_or_default()
}

/// The dialog of the page's `<input type="file">` (webview.rs `follow_picks`): the chosen paths, none when cancelled.
/// `before`: the file the input has. On GTK's thread.
pub async fn pick_files(multiple: bool, filter: Option<gtk::FileFilter>, before: Option<String>) -> Vec<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // (WebKit's own title for it, in the system's language.)
    let title = glib::dgettext(Some("WebKitGTK-4.1"), if multiple { "Select Files" } else { "Select File" });
    let dialog = gtk::FileChooserNative::new(Some(&title), main_gtk_window().as_ref(), gtk::FileChooserAction::Open, None, None);
    dialog.set_select_multiple(multiple);
    if let Some(filter) = filter {
        dialog.set_filter(&filter);
    }
    if let Some(before) = before {
        let _ = dialog.set_filename(before);
    }
    run_native(dialog, tx, |dialog| dialog.filenames().into_iter().map(|p| p.to_string_lossy().into_owned()).collect());
    rx.await.unwrap_or_default()
}

/// The save dialog: the chosen path, None when cancelled. Asks before writing over a file
/// (`do_overwrite_confirmation`, as Windows' dialog does with `FOS_OVERWRITEPROMPT`).
pub async fn save_dialog(options: &ppo_main::setup::SaveDialogOptions, title: Option<&str>) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (default_path, filters, title) = (options.default_path.clone(), options.filters.clone(), title.map(str::to_string));
    glib::MainContext::default().invoke(move || {
        let parent = main_gtk_window();
        let dialog = gtk::FileChooserNative::new(title.as_deref(), parent.as_ref(), gtk::FileChooserAction::Save, None, None);
        dialog.set_do_overwrite_confirmation(true);
        add_filters(&dialog, &filters);
        let path = Path::new(&default_path);
        if let Some(folder) = path.parent().filter(|p| p.is_absolute() && p.is_dir()) {
            let _ = dialog.set_current_folder(folder);
        }
        if let Some(name) = path.file_name() {
            dialog.set_current_name(&name.to_string_lossy());
        }
        run_native(dialog, tx, |dialog| dialog.filename().map(|p| p.to_string_lossy().into_owned()).into_iter().collect());
    });
    rx.await.ok().and_then(|paths: Vec<String>| paths.into_iter().next())
}

fn add_filters(dialog: &gtk::FileChooserNative, filters: &[(String, Vec<String>)]) {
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
        dialog.add_filter(filter);
    }
}

fn run_native(dialog: gtk::FileChooserNative, tx: tokio::sync::oneshot::Sender<Vec<String>>, chosen: impl Fn(&gtk::FileChooserNative) -> Vec<String> + 'static) {
    // The native dialog is not owned by GTK while it shows: its handler keeps it until its answer.
    let keep = std::cell::RefCell::new(Some(dialog.clone()));
    let tx = std::cell::Cell::new(Some(tx));
    dialog.connect_response(move |dialog, response| {
        let paths = if response == gtk::ResponseType::Accept { chosen(dialog) } else { Vec::new() };
        if let Some(tx) = tx.take() {
            let _ = tx.send(paths);
        }
        dialog.destroy();
        keep.borrow_mut().take();
    });
    dialog.show();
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
