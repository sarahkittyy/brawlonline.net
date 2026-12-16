//! The hand-over window (2026-12-01: our client closed and the desktop sat there
//! for 5 seconds, like a crash, before Brawlback loaded; now a prompt like the update prompt shows the
//! transfer). From the moment Brawlback's side has the match until its Dolphin runs the game, a small
//! window in the middle of the screen says what is happening, as the installer's "Updating Brawl
//! Online..." box does during an update: over our closing game, over the desktop in between, and over
//! Brawlback's Dolphin while it still shows nothing. It takes no focus and is in no taskbar; nothing in
//! it can be clicked.
//!
//! The logic is here; the window itself is the app's ([`HandOverWindows`]: hidden at first, frameless,
//! never focusable, not in the taskbar, always on top at "screen-saver" level, no menu bar, background
//! `#171a2e`, a sandboxed page without JavaScript, shown without taking focus once ready).

use crate::install::encode_uri_component;
use crate::transition_page::{transition_html, transition_phase_text, TRANSITION_SIZE};
use crate::types::{BrawlbackMatch, MatchPhase};
use crate::BoxFuture;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Gone after this long whatever happens: a match that never starts fails long before.
const LONGEST_MS: u64 = 90_000;

/// A screen's work area (`display.workArea`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where the window opens and how big it is. Everything else is fixed: hidden at first, no frame,
/// not resizable, movable, minimizable,
/// maximizable or fullscreenable, never focusable, not in the taskbar, always on top at the
/// "screen-saver" level (over a game that fills the screen without owning it), no menu bar,
/// background `#171a2e`, a sandboxed page without JavaScript; shown without taking focus
/// (`showInactive`) once its page is ready to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlace {
    pub width: u32,
    pub height: u32,
    pub x: i64,
    pub y: i64,
}

/// One hand-over window, as the app made it.
pub trait HandOverWindow: Send + Sync {
    fn is_destroyed(&self) -> bool;
    /// `window.loadURL(url)`; an error is the text `String(err)` gives (logged).
    fn load_url(&self, url: String) -> BoxFuture<'_, Result<(), String>>;
    fn destroy(&self);
}

/// What the app gives: the screens and the windows.
pub trait HandOverWindows: Send + Sync {
    /// `screen.getDisplayNearestPoint(point ?? screen.getCursorScreenPoint()).workArea`.
    fn work_area_near(&self, point: Option<(f64, f64)>) -> Result<WorkArea, String>;
    /// `new BrowserWindow({...})` with `place` and the fixed options above. An error is the thrown
    /// error's message.
    fn open(&self, place: WindowPlace) -> Result<Arc<dyn HandOverWindow>, String>;
}

/// `TransitionWindow`'s options.
#[derive(Clone)]
pub struct TransitionOptions {
    /// The launcher's Theme Color, or `None` for its default.
    pub theme_color: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// The middle of our game's window, or `None` when it is not known.
    pub near: Arc<dyn Fn() -> Option<(f64, f64)> + Send + Sync>,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
}

#[derive(Default)]
struct State {
    window: Option<Arc<dyn HandOverWindow>>,
    match_id: Option<String>,
    shown: String,
    /// Which window the running timer is for (`clearTimeout` on close).
    timer: Option<tokio::task::AbortHandle>,
}

#[derive(Clone)]
pub struct TransitionWindow {
    opts: TransitionOptions,
    windows: Arc<dyn HandOverWindows>,
    state: Arc<Mutex<State>>,
}

impl TransitionWindow {
    pub fn new(windows: Arc<dyn HandOverWindows>, opts: TransitionOptions) -> Self {
        TransitionWindow { opts, windows, state: Arc::default() }
    }

    /// Follows the match: shown while it is on its way to the game, gone once it plays or is over.
    pub fn follow(&self, m: Option<&BrawlbackMatch>) {
        let Some(m) = m.filter(|m| m.phase != MatchPhase::Playing) else {
            self.close();
            return;
        };
        let text = format!("{}\n{}", m.opponents.join("\n"), transition_phase_text(m.phase));
        {
            let mut state = self.state.lock().unwrap();
            if let Some(window) = state.window.clone().filter(|w| !w.is_destroyed()) {
                if state.match_id.as_deref() == Some(m.id.as_str()) {
                    if text != state.shown {
                        state.shown = text;
                        drop(state);
                        self.load(window, m);
                    }
                    return;
                }
            }
        }
        self.close();
        let opened = (|| {
            // Over the middle of our game's window when that is known, else in the middle of the screen
            // the cursor is on; always whole on one screen.
            let near = (self.opts.near)();
            let area = self.windows.work_area_near(near)?;
            let (width, height) = (f64::from(TRANSITION_SIZE.0), f64::from(TRANSITION_SIZE.1));
            let middle = near.unwrap_or((area.x + area.width / 2.0, area.y + area.height / 2.0));
            let within = |value: f64, low: f64, high: f64| ppo_common::js::math_round(value.max(low).min(high)) as i64;
            let place = WindowPlace {
                width: TRANSITION_SIZE.0,
                height: TRANSITION_SIZE.1,
                x: within(middle.0 - width / 2.0, area.x, area.x + area.width - width),
                y: within(middle.1 - height / 2.0, area.y, area.y + area.height - height),
            };
            self.windows.open(place)
        })();
        match opened {
            Ok(window) => {
                let timer = {
                    let this = self.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(LONGEST_MS)).await;
                        this.close();
                    })
                };
                {
                    let mut state = self.state.lock().unwrap();
                    state.window = Some(window.clone());
                    state.match_id = Some(m.id.clone());
                    state.shown = text;
                    state.timer = Some(timer.abort_handle());
                }
                self.load(window, m);
            }
            Err(message) => {
                // The match goes on without it.
                (self.opts.log)(&format!("The hand-over window could not be shown: {message}"));
                self.close();
            }
        }
    }

    fn load(&self, window: Arc<dyn HandOverWindow>, m: &BrawlbackMatch) {
        let page = transition_html(&m.opponents, m.phase, (self.opts.theme_color)().as_deref());
        let url = format!("data:text/html;charset=utf-8,{}", encode_uri_component(&page));
        let log = self.opts.log.clone();
        tokio::spawn(async move {
            if let Err(err) = window.load_url(url).await {
                log(&format!("The hand-over window did not load: {err}"));
            }
        });
    }

    pub fn close(&self) {
        let mut state = self.state.lock().unwrap();
        if let Some(timer) = state.timer.take() {
            timer.abort();
        }
        if let Some(window) = state.window.take() {
            if !window.is_destroyed() {
                window.destroy();
            }
        }
        state.match_id = None;
        state.shown = String::new();
    }
}
