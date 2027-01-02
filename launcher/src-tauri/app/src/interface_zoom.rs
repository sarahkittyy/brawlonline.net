//! The launcher sized by the `interfaceZoom` setting (Settings > Interface Size).
//!
//! The window grows or shrinks around the same page room, so the page keeps its layout at every
//! size (1406 x 821 at 110 %, 1154 x 679 at 90 % on Windows 11, the page 1264 x 711 CSS px
//! throughout); the size used is the setting's or the biggest level that fits the screen's work
//! area. Ctrl (on macOS Cmd or Ctrl) with + = - _ 0 and Ctrl + wheel change the setting, never the
//! browser's own zoom. Sizes are doubles with JavaScript's rounding (`js_round`), as the page
//! measures them, so a window comes out the same pixel for pixel at every level.

use serde_json::Value;

// The setting's sizes in percent, as Chrome's zoom steps, and its default (shared with the page).
use ppo_common::interface_zoom::{DEFAULT_INTERFACE_ZOOM, INTERFACE_ZOOM_LEVELS};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rectangle {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rectangle {
    pub fn size(&self) -> Size {
        Size { width: self.width, height: self.height }
    }
}

/// The window's smallest size at 100 % (docs/design/launcher-redesign.md checks names and rows down to a 980 px window).
/// At other sizes the page inside the frame scales with the zoom, so the layout always gets the same CSS px.
pub const MIN_WINDOW: Size = Size { width: 980.0, height: 450.0 };

/// JavaScript's `Math.round`: halves go up, also below zero.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// A stored zoom as one of the levels: the nearest one, or 100 % for a value that is not a number.
pub fn snap_interface_zoom(zoom: &Value) -> u32 {
    // (JSON has no NaN or Infinity: a number here is finite. A string of digits is not a number.)
    let Some(zoom) = zoom.as_f64().filter(|_| zoom.is_number()) else {
        return DEFAULT_INTERFACE_ZOOM;
    };
    let mut nearest = INTERFACE_ZOOM_LEVELS[0];
    for level in INTERFACE_ZOOM_LEVELS {
        if (f64::from(level) - zoom).abs() < (f64::from(nearest) - zoom).abs() {
            nearest = level;
        }
    }
    nearest
}

/// The level one step bigger (+1) or smaller (-1) than `zoom`, kept at the first and last levels.
pub fn step_interface_zoom(zoom: u32, direction: i32) -> u32 {
    let snapped = snap_interface_zoom(&Value::from(zoom));
    let index = INTERFACE_ZOOM_LEVELS.iter().position(|level| *level == snapped).unwrap_or(0) as i32;
    let next = (index + direction).clamp(0, INTERFACE_ZOOM_LEVELS.len() as i32 - 1);
    INTERFACE_ZOOM_LEVELS[next as usize]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomKey {
    In,
    Out,
    Reset,
}

/// A key press before the page gets it: `key` is the character the key types
/// with the modifiers held ("=", "+", "0"), as `KeyboardEvent.key`.
#[derive(Debug, Clone, Default)]
pub struct KeyInput {
    pub key_down: bool,
    pub key: String,
    pub control: bool,
    pub meta: bool,
    pub alt: bool,
    pub shift: bool,
}

/// What a key press does to the zoom: Ctrl (on macOS Cmd or Ctrl) with + or = bigger, - smaller, 0 back to 100 %.
pub fn interface_zoom_key(input: &KeyInput, is_mac: bool) -> Option<ZoomKey> {
    if !input.key_down || input.alt || !(input.control || (is_mac && input.meta)) {
        return None;
    }
    match input.key.as_str() {
        "+" | "=" => Some(ZoomKey::In),
        "-" | "_" => Some(ZoomKey::Out),
        "0" => (!input.shift).then_some(ZoomKey::Reset),
        _ => None,
    }
}

/// The biggest level (at least 100 %) whose smallest window fits in the screen's work area.
pub fn largest_fitting_zoom(work_area: Size, frame: Size) -> u32 {
    let mut largest = DEFAULT_INTERFACE_ZOOM;
    for level in INTERFACE_ZOOM_LEVELS {
        let min = minimum_window_size(level, frame);
        if level > largest && min.width <= work_area.width && min.height <= work_area.height {
            largest = level;
        }
    }
    largest
}

/// The window's smallest size at `zoom`: `MIN_WINDOW`'s page (inside the frame) scaled by the zoom, plus the frame.
pub fn minimum_window_size(zoom: u32, frame: Size) -> Size {
    let scale = |min: f64, frame_size: f64| ((min - frame_size) * f64::from(zoom) / 100.0).ceil() + frame_size;
    Size { width: scale(MIN_WINDOW.width, frame.width), height: scale(MIN_WINDOW.height, frame.height) }
}

/// The page's size in CSS px in a window of `bounds` at `zoom`.
pub fn page_size(bounds: Size, frame: Size, zoom: u32) -> Size {
    Size {
        width: (bounds.width - frame.width) * 100.0 / f64::from(zoom),
        height: (bounds.height - frame.height) * 100.0 / f64::from(zoom),
    }
}

/// The window's bounds for a page of `page` CSS px at `zoom`, no smaller than `min`: centred where the window is now
/// (`bounds`), and as big as the screen's work area at most, inside it.
pub fn window_bounds_for(bounds: Rectangle, frame: Size, page: Size, zoom: u32, min: Size, work_area: Rectangle) -> Rectangle {
    // (The minimum first, then the room: a minimum bigger than the room loses to the room.)
    let size = |page_side: f64, frame_side: f64, min_side: f64, room: f64| {
        (js_round(page_side * f64::from(zoom) / 100.0) + frame_side).max(min_side).min(room)
    };
    let width = size(page.width, frame.width, min.width, work_area.width);
    let height = size(page.height, frame.height, min.height, work_area.height);
    let place = |start: f64, outer: f64, side: f64, area_start: f64, area_side: f64| {
        js_round(start + (outer - side) / 2.0).max(area_start).min(area_start + area_side - side)
    };
    Rectangle {
        x: place(bounds.x, bounds.width, width, work_area.x, work_area.width),
        y: place(bounds.y, bounds.height, height, work_area.y, work_area.height),
        width,
        height,
    }
}

/// What the zoom asks of the window it sizes, in DIPs.
pub trait ZoomWindow {
    /// The window's outer size minus its page's.
    fn frame(&self) -> Size;
    fn bounds(&self) -> Rectangle;
    fn set_bounds(&self, bounds: Rectangle);
    /// The work area of the screen the window is on.
    fn work_area(&self) -> Rectangle;
    fn set_minimum_size(&self, size: Size);
    fn is_maximized(&self) -> bool;
    fn is_full_screen(&self) -> bool;
    /// The page's zoom factor.
    fn set_zoom_factor(&self, factor: f64);
}

/// Sizes the launcher by the `interfaceZoom` setting, now and whenever it changes: the page, and the window with it, so
/// a bigger size makes a bigger window rather than less room for the page. The window's minimum grows the same way, so
/// the page always has at least `MIN_WINDOW`'s; a level whose minimum window doesn't fit on the screen isn't used (the
/// biggest that fits is, and a change to it in Settings or with the keys goes back to that one). The keys above and
/// Ctrl + mouse wheel change the setting (so the size is kept for the next start). Dolphin is a separate program and is
/// not affected. The window is created at its 100 % size and hidden; this sizes it before it shows.
pub struct InterfaceZoom {
    /// Whether the window has a minimum size (not in development).
    enforce_minimum: bool,
    /// `settingsManager.get().settings.interfaceZoom`, as last heard.
    setting: Value,
    /// The zoom the window is sized for (it was created at 100 %).
    sized_for: u32,
    /// The bounds this last gave the window and the page size they were for: while the window still has them, the next
    /// size starts from that page, not from a window the screen made smaller (200 % and back gives the 100 % window again).
    sized: Option<(Rectangle, Size)>,
}

impl InterfaceZoom {
    /// The zoom of a window just made, applied once.
    pub fn attach(window: &dyn ZoomWindow, setting: Value, enforce_minimum: bool) -> Self {
        let mut zoom = Self { enforce_minimum, setting, sized_for: DEFAULT_INTERFACE_ZOOM, sized: None };
        if enforce_minimum {
            window.set_minimum_size(minimum_window_size(DEFAULT_INTERFACE_ZOOM, window.frame()));
        }
        zoom.apply(window);
        zoom
    }

    fn fitting(&self, window: &dyn ZoomWindow) -> u32 {
        largest_fitting_zoom(window.work_area().size(), window.frame())
    }

    fn current(&self) -> u32 {
        snap_interface_zoom(&self.setting)
    }

    /// The zoom in use: the setting's, or the biggest that fits the screen.
    pub fn used(&self, window: &dyn ZoomWindow) -> u32 {
        self.current().min(self.fitting(window))
    }

    /// On every page load, every move between pages, a move of the window (another screen may not
    /// fit this size) and a change of the setting.
    pub fn apply(&mut self, window: &dyn ZoomWindow) {
        let zoom = self.used(window);
        if zoom != self.sized_for {
            let frame = window.frame();
            let min = minimum_window_size(zoom, frame);
            if self.enforce_minimum {
                window.set_minimum_size(min);
            }
            if !window.is_maximized() && !window.is_full_screen() {
                let bounds = window.bounds();
                let page = match self.sized {
                    Some((sized_bounds, page)) if sized_bounds == bounds => page,
                    _ => page_size(bounds.size(), frame, self.sized_for),
                };
                let min_for_bounds = if self.enforce_minimum { min } else { Size { width: 0.0, height: 0.0 } };
                window.set_bounds(window_bounds_for(bounds, frame, page, zoom, min_for_bounds, window.work_area()));
                self.sized = Some((window.bounds(), page));
            }
            self.sized_for = zoom;
        }
        window.set_zoom_factor(f64::from(zoom) / 100.0);
    }

    /// The setting changed (`onSettingChange("interfaceZoom")`). Some(level) when it was set to a
    /// level too big for the screen: the setting is to go back to that level, the biggest that fits.
    pub fn setting_changed(&mut self, window: &dyn ZoomWindow, setting: Value) -> Option<u32> {
        self.setting = setting;
        if self.current() > self.fitting(window) {
            Some(self.update(window, self.current()))
        } else {
            self.apply(window);
            None
        }
    }

    /// The level to store for a wish of `zoom`: no bigger than fits (`update`).
    pub fn update(&self, window: &dyn ZoomWindow, zoom: u32) -> u32 {
        zoom.min(self.fitting(window))
    }

    /// The level to store after a zoom key.
    pub fn key(&self, window: &dyn ZoomWindow, key: ZoomKey) -> u32 {
        let wish = match key {
            ZoomKey::Reset => DEFAULT_INTERFACE_ZOOM,
            ZoomKey::In => step_interface_zoom(self.used(window), 1),
            ZoomKey::Out => step_interface_zoom(self.used(window), -1),
        };
        self.update(window, wish)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::{Cell, RefCell};

    fn key(k: &str, control: bool, meta: bool, alt: bool, shift: bool) -> KeyInput {
        KeyInput { key_down: true, key: k.to_string(), control, meta, alt, shift }
    }

    // The setting's values, keys and sizes.

    #[test]
    fn snaps_a_stored_value_to_the_nearest_level_or_100_for_junk() {
        assert_eq!(snap_interface_zoom(&json!(100)), 100);
        assert_eq!(snap_interface_zoom(&json!(130)), 125);
        assert_eq!(snap_interface_zoom(&json!(500)), 200);
        assert_eq!(snap_interface_zoom(&json!(10)), 80);
        assert_eq!(snap_interface_zoom(&Value::Null), 100);
        assert_eq!(snap_interface_zoom(&json!("150")), 100);
        // (NaN: not a value JSON carries; a stored NaN reads back as null.)
        assert_eq!(snap_interface_zoom(&json!(null)), 100);
    }

    #[test]
    fn steps_one_level_and_stops_at_the_ends() {
        assert_eq!(step_interface_zoom(100, 1), 110);
        assert_eq!(step_interface_zoom(110, 1), 125);
        assert_eq!(step_interface_zoom(100, -1), 90);
        assert_eq!(step_interface_zoom(200, 1), 200);
        assert_eq!(step_interface_zoom(80, -1), 80);
        assert_eq!(step_interface_zoom(snap_interface_zoom(&Value::Null), 1), 110);
    }

    #[test]
    fn reads_ctrl_or_cmd_on_macos_with_plus_equals_minus_underscore_0() {
        assert_eq!(interface_zoom_key(&key("=", true, false, false, false), false), Some(ZoomKey::In));
        assert_eq!(interface_zoom_key(&key("+", true, false, false, true), false), Some(ZoomKey::In));
        assert_eq!(interface_zoom_key(&key("-", true, false, false, false), false), Some(ZoomKey::Out));
        assert_eq!(interface_zoom_key(&key("0", true, false, false, false), false), Some(ZoomKey::Reset));
        for (control, meta) in [(false, true), (true, false)] {
            assert_eq!(interface_zoom_key(&key("=", control, meta, false, false), true), Some(ZoomKey::In));
            assert_eq!(interface_zoom_key(&key("+", control, meta, false, true), true), Some(ZoomKey::In));
            assert_eq!(interface_zoom_key(&key("-", control, meta, false, false), true), Some(ZoomKey::Out));
            assert_eq!(interface_zoom_key(&key("0", control, meta, false, false), true), Some(ZoomKey::Reset));
        }
    }

    #[test]
    fn ignores_everything_else() {
        assert_eq!(interface_zoom_key(&key("=", false, false, false, false), false), None);
        assert_eq!(interface_zoom_key(&key("=", false, true, false, false), false), None);
        assert_eq!(interface_zoom_key(&key("=", false, false, false, false), true), None);
        assert_eq!(interface_zoom_key(&key("=", false, true, true, false), true), None);
        assert_eq!(interface_zoom_key(&key("=", true, false, true, false), false), None);
        assert_eq!(interface_zoom_key(&key("0", true, false, false, true), false), None);
        assert_eq!(interface_zoom_key(&key("a", true, false, false, false), false), None);
        let up = KeyInput { key_down: false, ..key("=", true, false, false, false) };
        assert_eq!(interface_zoom_key(&up, false), None);
    }

    // Windows 11's frame around the page: 16 px wide, 39 px high (title bar included).
    const FRAME: Size = Size { width: 16.0, height: 39.0 };

    fn size(width: f64, height: f64) -> Size {
        Size { width, height }
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rectangle {
        Rectangle { x, y, width, height }
    }

    #[test]
    fn scales_the_windows_minimum_page_with_the_zoom_the_frame_not() {
        assert_eq!(minimum_window_size(100, FRAME), size(980.0, 450.0));
        assert_eq!(minimum_window_size(125, FRAME), size(1221.0, 553.0));
        assert_eq!(minimum_window_size(200, FRAME), size(1944.0, 861.0));
    }

    #[test]
    fn uses_the_biggest_level_whose_minimum_window_fits_the_screen_never_less_than_100() {
        // 1920 x 1080 at 100 % Windows scaling (taskbar 40 px).
        assert_eq!(largest_fitting_zoom(size(1920.0, 1040.0), FRAME), 175);
        // 1920 x 1080 at 150 %, and 1366 x 768 at 100 %.
        assert_eq!(largest_fitting_zoom(size(1280.0, 693.0), FRAME), 125);
        assert_eq!(largest_fitting_zoom(size(1366.0, 728.0), FRAME), 125);
        // 2560 x 1440: every level.
        assert_eq!(largest_fitting_zoom(size(2560.0, 1400.0), FRAME), 200);
        // Smaller than the 100 % window: 100 % all the same.
        assert_eq!(largest_fitting_zoom(size(800.0, 600.0), FRAME), 100);
    }

    #[test]
    fn sizes_the_window_for_the_page_at_the_zoom_centred_where_it_was_inside_the_screen() {
        let work_area = rect(0.0, 0.0, 1920.0, 1040.0);
        let window = rect(320.0, 145.0, 1280.0, 750.0);
        let page = page_size(window.size(), FRAME, 100);
        assert_eq!(page, size(1264.0, 711.0));
        // The page 1264 x 711 at 125 % is 1580 x 889: the window grows around its centre.
        let at125 = window_bounds_for(window, FRAME, page, 125, minimum_window_size(125, FRAME), work_area);
        assert_eq!(at125, rect(162.0, 56.0, 1596.0, 928.0));
        assert_eq!(page_size(at125.size(), FRAME, 125).width, 1264.0);
        assert!((page_size(at125.size(), FRAME, 125).height - 711.0).abs() < 0.5);
        // And back.
        assert_eq!(window_bounds_for(at125, FRAME, page, 100, minimum_window_size(100, FRAME), work_area), window);
        // Bigger than the screen: as big as the work area, inside it.
        assert_eq!(
            window_bounds_for(window, FRAME, page, 175, minimum_window_size(175, FRAME), work_area),
            rect(0.0, 0.0, 1920.0, 1040.0)
        );
        // In a corner of a second screen: moved back inside it.
        let second = rect(1920.0, 0.0, 1920.0, 1040.0);
        let corner = rect(2600.0, 250.0, 1280.0, 750.0);
        assert_eq!(
            window_bounds_for(corner, FRAME, page, 125, size(0.0, 0.0), second),
            rect(2244.0, 112.0, 1596.0, 928.0)
        );
    }

    #[test]
    fn never_makes_the_window_smaller_than_its_minimum() {
        let work_area = rect(0.0, 0.0, 1920.0, 1040.0);
        let min = minimum_window_size(80, FRAME);
        let window = rect(0.0, 0.0, 980.0, 450.0);
        let small = window_bounds_for(window, FRAME, page_size(window.size(), FRAME, 100), 80, min, work_area);
        assert_eq!((small.width, small.height), (min.width, min.height));
    }

    // The zoom on a window that records what it is told.
    struct FakeWindow {
        bounds: Cell<Rectangle>,
        work_area: Cell<Rectangle>,
        minimum: Cell<Option<Size>>,
        factors: RefCell<Vec<f64>>,
        maximized: Cell<bool>,
    }

    impl ZoomWindow for FakeWindow {
        fn frame(&self) -> Size {
            FRAME
        }
        fn bounds(&self) -> Rectangle {
            self.bounds.get()
        }
        fn set_bounds(&self, bounds: Rectangle) {
            self.bounds.set(bounds);
        }
        fn work_area(&self) -> Rectangle {
            self.work_area.get()
        }
        fn set_minimum_size(&self, size: Size) {
            self.minimum.set(Some(size));
        }
        fn is_maximized(&self) -> bool {
            self.maximized.get()
        }
        fn is_full_screen(&self) -> bool {
            false
        }
        fn set_zoom_factor(&self, factor: f64) {
            self.factors.borrow_mut().push(factor);
        }
    }

    fn fake() -> FakeWindow {
        FakeWindow {
            bounds: Cell::new(rect(320.0, 145.0, 1280.0, 750.0)),
            work_area: Cell::new(rect(0.0, 0.0, 1920.0, 1040.0)),
            minimum: Cell::new(None),
            factors: RefCell::new(Vec::new()),
            maximized: Cell::new(false),
        }
    }

    #[test]
    fn the_window_grows_with_the_setting_and_comes_back() {
        let window = fake();
        let mut zoom = InterfaceZoom::attach(&window, json!(100), true);
        assert_eq!(window.minimum.get(), Some(size(980.0, 450.0)));
        assert_eq!(window.bounds.get(), rect(320.0, 145.0, 1280.0, 750.0));
        assert_eq!(*window.factors.borrow(), vec![1.0]);

        assert_eq!(zoom.setting_changed(&window, json!(125)), None);
        assert_eq!(window.bounds.get(), rect(162.0, 56.0, 1596.0, 928.0));
        assert_eq!(window.minimum.get(), Some(size(1221.0, 553.0)));
        assert_eq!(window.factors.borrow().last(), Some(&1.25));

        // 200 % does not fit a 1920 px screen: the setting is to go back to 175 %.
        assert_eq!(zoom.setting_changed(&window, json!(200)), Some(175));
        assert_eq!(zoom.setting_changed(&window, json!(175)), None);
        assert_eq!(window.bounds.get(), rect(0.0, 0.0, 1920.0, 1040.0));

        // Back at 100 %: the window it started as, not one worked out from the screen-sized one.
        assert_eq!(zoom.setting_changed(&window, json!(100)), None);
        assert_eq!((window.bounds.get().width, window.bounds.get().height), (1280.0, 750.0));
    }

    #[test]
    fn a_stored_size_is_used_at_the_start_and_the_keys_step_from_the_one_in_use() {
        let window = fake();
        let zoom = InterfaceZoom::attach(&window, json!(150), false);
        assert_eq!(window.minimum.get(), None);
        assert_eq!(window.factors.borrow().last(), Some(&1.5));
        assert_eq!(window.bounds.get().width, js_round(1264.0 * 1.5) + 16.0);
        assert_eq!(zoom.key(&window, ZoomKey::In), 175);
        assert_eq!(zoom.key(&window, ZoomKey::Out), 125);
        assert_eq!(zoom.key(&window, ZoomKey::Reset), 100);
        // A maximized window keeps its bounds; the page still zooms.
        let window = fake();
        window.maximized.set(true);
        InterfaceZoom::attach(&window, json!(125), true);
        assert_eq!(window.bounds.get(), rect(320.0, 145.0, 1280.0, 750.0));
        assert_eq!(window.factors.borrow().last(), Some(&1.25));
    }
}
