//! Qt's saved window geometry (qt_geometry.rs), case by case.
use ppo_brawlback::qt_geometry::{our_game_geometry, qt_geometry_rect, read_qt_geometry, write_qt_geometry, QtRect};

// Our Dolphin's own Qt.ini, as QSettings wrote it: the main window at 960,460, 800 by 600.
const MAIN: &str = r"@ByteArray(\x1\xd9\xd0\xcb\0\x3\0\0\0\0\x3\xc0\0\0\x1\xad\0\0\x6\xdf\0\0\x4#\0\0\x3\xc0\0\0\x1\xcc\0\0\x6\xdf\0\0\x4#\0\0\0\0\0\0\0\0\n\0\0\0\x3\xc0\0\0\x1\xcc\0\0\x6\xdf\0\0\x4#)";
const RENDER: &str = r"geometry=@ByteArray(\x1\xd9\xd0\xcb\0\x3\0\0\0\0\0\0\xff\xff\xff\xf8\0\0\t\xff\0\0\x5w\0\0\x4\x9e\0\0\x2\x8e\0\0\a\xe\0\0\x4m\0\0\0\0\x2\0\0\0\n\0\0\0\0\0\0\0\0\x17\0\0\t\xff\0\0\x5w)";

fn qt_ini() -> String {
    [
        "[memorywidget]",
        "inputcombo=1",
        "\"geometry=not this one\"",
        "[mainwindow]",
        r"state=@ByteArray(\0\0)",
        &format!("geometry={MAIN}"),
        "[renderwidget]",
        RENDER,
        "",
    ]
    .join("\r\n")
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Option<QtRect> {
    Some(QtRect { x, y, width, height })
}

#[test]
fn is_read_as_the_file_has_it_by_section() {
    let qt = qt_ini();
    assert_eq!(read_qt_geometry(&qt, "mainwindow").as_deref(), Some(MAIN));
    assert_eq!(read_qt_geometry(&qt, "MainWindow").as_deref(), Some(MAIN));
    assert_eq!(read_qt_geometry(&qt, "netplaydialog"), None);
    assert_eq!(read_qt_geometry("", "mainwindow"), None);
}

#[test]
fn says_where_the_window_is_its_normal_rectangle() {
    let qt = qt_ini();
    assert_eq!(qt_geometry_rect(MAIN), rect(960, 460, 800, 600));
    // The render window's: a letter after an escape is a byte of its own ("\x5w" is 5, then "w").
    assert_eq!(qt_geometry_rect(&read_qt_geometry(&qt, "renderwidget").unwrap()), rect(1182, 654, 625, 480));
    // Quoted, as QSettings writes a value with a character it quotes for.
    assert_eq!(qt_geometry_rect(&format!("\"{MAIN}\"")), rect(960, 460, 800, 600));
    for not in ["".to_string(), "1".to_string(), r"@ByteArray(\x1\x2)".to_string(), format!("@ByteArray({})", r"\0".repeat(48))] {
        assert_eq!(qt_geometry_rect(&not), None);
    }
}

#[test]
fn is_given_to_another_dolphin_s_window_the_rest_of_its_file_kept() {
    let theirs = "[memorywidget]\ninputcombo=1\n[renderwidget]\nfloating=false\ngeometry=old\n[other]\na=1\n";
    assert_eq!(
        write_qt_geometry(theirs, "renderwidget", MAIN),
        format!("[memorywidget]\ninputcombo=1\n[renderwidget]\nfloating=false\ngeometry={MAIN}\n[other]\na=1\n")
    );
    assert_eq!(
        write_qt_geometry("[renderwidget]\nfloating=false\n", "renderwidget", MAIN),
        format!("[renderwidget]\ngeometry={MAIN}\nfloating=false\n")
    );
    assert_eq!(write_qt_geometry("", "renderwidget", MAIN), format!("[renderwidget]\ngeometry={MAIN}\n"));
    assert_eq!(
        read_qt_geometry(&write_qt_geometry(&qt_ini(), "renderwidget", MAIN), "renderwidget").as_deref(),
        Some(MAIN)
    );
}

#[test]
fn of_our_game_is_the_render_window_s_the_main_window_s_only_when_the_game_renders_to_it() {
    // Bug report #442: the main window (the game list) kept on a second screen sent Brawlback's
    // Dolphin there, fullscreen, while our game played on the first.
    let qt = qt_ini();
    let render = read_qt_geometry(&qt, "renderwidget");
    assert_eq!(our_game_geometry(&qt, ""), render);
    assert_eq!(our_game_geometry(&qt, "[Display]\nFullscreen = True\nRenderToMain = False\n"), render);
    assert_eq!(our_game_geometry(&qt, "[Display]\r\nRenderToMain = True\r\n").as_deref(), Some(MAIN));
    // None kept (or one without a size): nothing to hand over, not the main window's.
    let no_render = qt.replace(&format!("[renderwidget]\r\n{RENDER}"), "[renderwidget]\r\ngeometry=@ByteArray()");
    assert_ne!(no_render, qt);
    assert_eq!(our_game_geometry(&no_render, ""), None);
    assert_eq!(our_game_geometry(&format!("[mainwindow]\ngeometry={MAIN}\n"), ""), None);
    assert_eq!(our_game_geometry("", ""), None);
}
