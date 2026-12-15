//! Files dragged out of the window on Linux (file_drag.rs): Electron's `webContents.startDrag`
//! there (Chromium's GTK/X11 drag source) offers the files as `text/uri-list`, lets the target copy
//! or link them, and draws the transparent picture it is given. Here a GTK drag of the window
//! itself, started with the mouse press the page's drag began with (Wayland and X11 both want the
//! event that started it).

use gtk::prelude::*;
use std::cell::RefCell;

thread_local! {
    /// The files of the drag under way, for `drag-data-get`.
    static FILES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The last mouse press on the page: the drag starts with it.
    static LAST_PRESS: RefCell<Option<gtk::gdk::Event>> = const { RefCell::new(None) };
    /// The windows whose signals are connected.
    static READY: RefCell<Vec<gtk::Window>> = const { RefCell::new(Vec::new()) };
}

/// Notes the page's mouse presses (the web view's `button-press-event`, left to the page).
pub fn follow_presses(webview: &webkit2gtk::WebView) {
    webview.connect_button_press_event(|_, event| {
        let event: &gtk::gdk::Event = event;
        LAST_PRESS.with(|last| *last.borrow_mut() = Some(event.clone()));
        glib::Propagation::Proceed
    });
}

fn prepare(window: &gtk::Window) {
    if READY.with(|ready| ready.borrow().iter().any(|w| w == window)) {
        return;
    }
    READY.with(|ready| ready.borrow_mut().push(window.clone()));
    window.connect_drag_begin(|_, context| {
        // Electron is given a transparent picture: nothing is drawn under the pointer.
        if let Some(pixbuf) = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 1, 1) {
            pixbuf.fill(0);
            context.drag_set_icon_pixbuf(&pixbuf, 0, 0);
        }
    });
    window.connect_drag_data_get(|_, _, data, _, _| {
        let uris: Vec<String> = FILES.with(|files| files.borrow().iter().map(|file| super::desktop::file_uri(std::path::Path::new(file))).collect());
        let uris: Vec<&str> = uris.iter().map(String::as_str).collect();
        data.set_uris(&uris);
    });
    window.connect_drag_end(|_, _| FILES.with(|files| files.borrow_mut().clear()));
}

/// Starts the drag (on the GTK thread). Files that do not exist are left out, as Chromium leaves
/// them out of the drag's data; none left is an error.
pub fn drag(window: &gtk::Window, files: &[String]) -> anyhow::Result<()> {
    let existing: Vec<String> = files.iter().filter(|file| std::path::Path::new(file).exists()).cloned().collect();
    if existing.is_empty() {
        anyhow::bail!("none of the files exists");
    }
    prepare(window);
    FILES.with(|f| *f.borrow_mut() = existing);
    let targets = gtk::TargetList::new(&[gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::OTHER_APP, 0)]);
    let event = LAST_PRESS.with(|last| last.borrow().clone());
    let started = window.drag_begin_with_coordinates(
        &targets,
        gtk::gdk::DragAction::COPY | gtk::gdk::DragAction::LINK,
        1,
        event.as_ref(),
        -1,
        -1,
    );
    if started.is_none() {
        anyhow::bail!("GTK did not start the drag");
    }
    Ok(())
}
