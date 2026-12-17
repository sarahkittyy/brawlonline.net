//! Multiview (docs/design/multiview.md): a window of up to four spectated games in a 2x2 grid, filled by
//! dragging Spectate's rows onto it.
//!
//! Each cell is a spectate client of its own (playback instance `multiview-<n>`, its games in
//! `<Spectate>/multiview-<n>`, its own spectator chat), which follows its set as the main one does, never
//! closes at the end and never plays on to another set. The games' windows are the engines' own: each is
//! told where its cell is on screen (`<comm>.window.json`, ReplayPlayback.h's WindowPlacement) and puts
//! its window there, without a frame. A cell's zoom and close are buttons on its game's own overlay,
//! which asks through its status (`multiviewRequest`).
//!
//! The window itself is the app's ([`MultiviewWindow`]): it tells where the cells are ([`Multiview::set_cells`])
//! and when it gets the keyboard ([`Multiview::raise_games`]); this module tells it what to show.
//!
//! A drag from Spectate is the page's pointer, not the system's drag and drop: the page says where a drag
//! starts and ends, and the cell is the one under the pointer as it ends. With the mouse, where the app can
//! read its button (Windows), the button's release also ends it: the page can lose the pointer before it is
//! let go (a game's window that opens meanwhile takes the focus), and that drag still drops.
//!
//! Every game that ends whole in a cell is copied to `<replays folder>/Multiview Replays/<set>/Game <n>.brep`.

use crate::chain::detach;
use crate::setup::{destructure, handle, Parts};
use crate::spectate_client::SpectateClient;
use crate::types::{SpectateState, SpectateStatus, WatchResult};
use crate::uid::Uid;
use ppo_core::Scope;
use ppo_ipc::{Events, Registry, Success};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The unscoped log.
const LOG: Scope = Scope::new("");

/// The cells: a 2x2 grid.
pub const CELLS: usize = 4;

/// Each cell's playback instance (and its portable Emissary root, emissary.rs EMISSARY_MULTIVIEW_FOLDERS).
pub const CELL_IDS: [&str; CELLS] = ["multiview-1", "multiview-2", "multiview-3", "multiview-4"];

/// The folder in the replays folder where Multiview's games are kept.
pub const REPLAYS_FOLDER: &str = "Multiview Replays";

/// How often the cell under the pointer is read while a row is dragged.
const HOVER_POLL: Duration = Duration::from_millis(50);

/// After the others: a zoomed cell's game is raised last, so that it is the one on top.
const ZOOMED_RAISE_DELAY: Duration = Duration::from_millis(400);

/// `{}` → `{ success: true }`: opens the window (or brings it forward).
pub const MULTIVIEW_OPEN: &str = "multiview_open";
/// `{ uid, stream, mouse }` → `{ open: boolean }`: a Spectate row is dragged (nothing when the window is not
/// open); `mouse`: with the mouse, whose button's release also drops it where the app can read it.
pub const MULTIVIEW_DRAG_START: &str = "multiview_dragStart";
/// `{ drop, lost }` → `{ cell: number | null }`: the drag is over; with `drop`, its game goes to the cell under
/// the pointer (0-3), if any. `lost`: the page lost the pointer before its release; a mouse drag then drops
/// at the button's release where the app can read it (and is cancelled where it can't).
pub const MULTIVIEW_DRAG_END: &str = "multiview_dragEnd";
/// `{}` → `{ state: MultiviewState }`
pub const MULTIVIEW_GET_STATE: &str = "multiview_getState";
/// To the page: `{ state: MultiviewState }`
pub const MULTIVIEW_STATE_CHANGED_EVENT: &str = "multiview_stateChanged";

/// A rectangle on screen, in the units the engines place their windows in (pixels on Windows and Linux,
/// points on macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Where the window's cells are on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub cells: [Rect; CELLS],
    /// The whole grid: a zoomed cell's place.
    pub grid: Rect,
}

/// The app's Multiview window.
pub trait MultiviewWindow: Send + Sync {
    /// Opens the window, or brings it forward when it is open.
    fn open(&self);
    /// The cell (0-3) under the mouse pointer, while the window is open.
    fn cell_at_pointer(&self) -> Option<usize>;
    /// Whether the mouse's primary button is held now, where the app can read it whatever window has the
    /// mouse (else None).
    fn primary_button_down(&self) -> Option<bool>;
    /// Above the games (a row is dragged: its cells show where it goes), or back below them.
    fn set_above_games(&self, above: bool);
    /// What its page shows (the cells, the drag).
    fn show(&self, view: Value);
    /// Puts the windows of these processes above it, the last on top, without the keyboard. False when this
    /// platform leaves it to the games themselves (they raise their own windows when their file says so).
    fn raise_games(&self, pids: &[u32]) -> bool;
    /// Whether the process `pid` shows a window yet, where the launcher raises the games itself (else None).
    fn game_window_shown(&self, pid: u32) -> Option<bool>;
    /// The volume (0-1) of the process `pid`'s sound in the system's mixer (Windows' per-app volume). None
    /// before its sound starts, and where the platform has no such volume.
    fn game_volume(&self, pid: u32) -> Option<f32>;
    /// Sets the process `pid`'s volume in the system's mixer. False when it has no sound yet (or the
    /// platform has no such volume).
    fn set_game_volume(&self, pid: u32, volume: f32) -> bool;
}

struct Drag {
    uid: Uid,
    stream: Value,
    hover: Option<usize>,
    /// With the mouse: the button's release drops it (where the app reads the button).
    mouse: bool,
}

#[derive(Default)]
struct State {
    layout: Option<Layout>,
    zoomed: Option<usize>,
    /// Each cell's raise count (its window goes on top when it changes).
    raise: [u64; CELLS],
    drag: Option<Drag>,
    /// Drags started (each one's pointer watch stops when another starts).
    drag_count: u64,
    /// Each cell's game's last `multiviewRequest.seq` (0: none since it started).
    request_seq: [u64; CELLS],
    /// Multiview Replays' folder of each stream (set) watched.
    folders: HashMap<String, String>,
    /// The process of each cell's game whose window was put above Multiview once it showed.
    raised_pid: [Option<u32>; CELLS],
    /// Why each cell's last game was refused (its message shows in the empty cell).
    refused: [Option<String>; CELLS],
    /// Each cell's game's process and when it was first seen (a count: the highest is the last opened).
    opened: [Option<(u32, u64)>; CELLS],
    opened_count: u64,
    /// The process of each cell's game whose mixer volume is settled: set to the last opened game's, or
    /// kept as it came when there was none to follow.
    volume_pid: [Option<u32>; CELLS],
    /// The last opened game's volume as last read: a new game follows it when no other game plays.
    last_volume: Option<f32>,
}

struct Inner {
    cells: Vec<SpectateClient>,
    parts: Parts,
    window: Arc<dyn MultiviewWindow>,
    events: Events,
    state: Mutex<State>,
}

/// Multiview's cells. Cheap to clone.
#[derive(Clone)]
pub struct Multiview(Arc<Inner>);

/// Sets Multiview up: its cells' clients and its endpoints.
pub(crate) fn setup(registry: &mut Registry, events: Events, parts: Parts, window: Arc<dyn MultiviewWindow>) -> Multiview {
    let cells = CELL_IDS
        .iter()
        .map(|&id| {
            let chat = parts.chat(id);
            let dolphin = parts.dolphin.clone();
            let dir = Arc::new(move || dolphin.spectate_dir().map(|dir| ppo_common::node_path::join(&[&dir, id])));
            // Held at the set's end (docs/design/multiview.md §0): never closed, never on to another set.
            parts.client(id, dir, Arc::new(|| false), chat)
        })
        .collect();
    let multiview = Multiview(Arc::new(Inner { cells, parts, window, events, state: Mutex::default() }));
    for (cell, client) in multiview.0.cells.iter().enumerate() {
        let weak = Arc::downgrade(&multiview.0);
        client.set_on_status(Some(Arc::new(move |status| {
            if let Some(inner) = weak.upgrade() {
                Multiview(inner).on_status(cell, status);
            }
        })));
        let weak = Arc::downgrade(&multiview.0);
        client.set_on_game_ended(Some(Arc::new(move |stream, path| {
            if let Some(inner) = weak.upgrade() {
                Multiview(inner).keep_game(cell, stream, path);
            }
        })));
        let weak = Arc::downgrade(&multiview.0);
        let _ = client.on_state(move |_| {
            if let Some(inner) = weak.upgrade() {
                Multiview(inner).changed();
            }
        });
    }
    register(registry, &multiview);
    multiview
}

fn register(registry: &mut Registry, multiview: &Multiview) {
    let m = multiview.clone();
    handle(registry, MULTIVIEW_OPEN, move |_: Value| {
        let m = m.clone();
        async move {
            m.0.window.open();
            Ok(Success::OK)
        }
    });
    let m = multiview.clone();
    handle(registry, MULTIVIEW_DRAG_START, move |payload: Value| {
        let m = m.clone();
        async move {
            destructure(&payload, "uid")?;
            let mouse = payload.get("mouse").and_then(Value::as_bool).unwrap_or(false);
            let open = m.drag_start(Uid::of(&payload, "uid"), payload.get("stream").cloned().unwrap_or(Value::Null), mouse);
            Ok(json!({ "open": open }))
        }
    });
    let m = multiview.clone();
    handle(registry, MULTIVIEW_DRAG_END, move |payload: Value| {
        let m = m.clone();
        async move {
            let drop = payload.get("drop").and_then(Value::as_bool).unwrap_or(false);
            let lost = payload.get("lost").and_then(Value::as_bool).unwrap_or(false);
            Ok(json!({ "cell": m.drag_end(drop, lost).await }))
        }
    });
    let m = multiview.clone();
    handle(registry, MULTIVIEW_GET_STATE, move |_: Value| {
        let m = m.clone();
        async move { Ok(json!({ "state": m.page_state() })) }
    });
}

impl Multiview {
    /// Each cell's spectate client (the live games feed is set on them as on the main one).
    pub fn clients(&self) -> &[SpectateClient] {
        &self.0.cells
    }

    /// The window opened, moved or was resized (`Some`), or closed (`None`: every cell stops and its game
    /// closes).
    pub fn set_cells(&self, layout: Option<Layout>) {
        let closed = {
            let mut state = self.0.state.lock().unwrap();
            if state.layout == layout {
                return;
            }
            let closed = state.layout.is_some() && layout.is_none();
            state.layout = layout;
            if closed {
                state.zoomed = None;
                state.drag = None;
            }
            closed
        };
        if closed {
            LOG.info("multiview: closed");
            self.remember_volume(None);
            for cell in 0..CELLS {
                self.clear_cell(cell);
            }
        }
        self.place();
        self.changed();
    }

    /// The window got the keyboard (or a drag over it ended): the games go back above it.
    pub fn raise_games(&self) {
        let (zoomed, filled): (Option<usize>, Vec<usize>) = {
            let state = self.0.state.lock().unwrap();
            if state.layout.is_none() || state.drag.is_some() {
                return;
            }
            (state.zoomed, (0..CELLS).filter(|&c| self.filled(c)).collect())
        };
        // The zoomed one last: on top.
        let mut order: Vec<usize> = filled.iter().copied().filter(|&c| Some(c) != zoomed).collect();
        order.extend(zoomed.filter(|c| filled.contains(c)));
        let pids: Vec<u32> = order.iter().filter_map(|&c| self.0.parts.dolphin.playback_pid(CELL_IDS[c])).collect();
        if self.0.window.raise_games(&pids) {
            return;
        }
        {
            let mut state = self.0.state.lock().unwrap();
            for &c in &order {
                if Some(c) != zoomed {
                    state.raise[c] += 1;
                }
            }
        }
        self.place();
        if let Some(zoomed) = zoomed.filter(|c| filled.contains(c)) {
            let this = self.clone();
            detach(async move {
                tokio::time::sleep(ZOOMED_RAISE_DELAY).await;
                this.0.state.lock().unwrap().raise[zoomed] += 1;
                this.place();
            });
        }
    }

    fn filled(&self, cell: usize) -> bool {
        self.0.cells[cell].get_state().status != SpectateStatus::Idle
    }

    /// Each cell's place, written for its game (also for one not open yet: it opens there).
    fn place(&self) {
        let windows: Vec<Option<Value>> = {
            let state = self.0.state.lock().unwrap();
            (0..CELLS)
                .map(|cell| {
                    let layout = state.layout?;
                    let zoomed = state.zoomed == Some(cell);
                    let rect = if zoomed { layout.grid } else { layout.cells[cell] };
                    Some(json!({
                        "x": rect.x,
                        "y": rect.y,
                        "width": rect.width,
                        "height": rect.height,
                        "raise": state.raise[cell],
                        "multiview": true,
                        "zoomed": zoomed,
                    }))
                })
                .collect()
        };
        for (cell, window) in windows.into_iter().enumerate() {
            detach(self.0.parts.dolphin.set_playback_window(CELL_IDS[cell], window));
        }
    }

    /// Puts the stream `stream` in `cell` (replacing what it showed). A stream already in another cell
    /// stays there (not one that cell couldn't play: it holds nothing).
    pub async fn watch(&self, cell: usize, uid: Uid, stream: Value) {
        if cell >= CELLS {
            return;
        }
        let elsewhere = self.0.cells.iter().position(|c| {
            let st = c.get_state();
            !matches!(st.status, SpectateStatus::Idle | SpectateStatus::Error) && st.stream.as_deref().is_some_and(|s| Some(s) == stream.as_str())
        });
        if let Some(other) = elsewhere {
            LOG.info(format!("multiview: {} is already in cell {}", stream.as_str().unwrap_or_default(), other + 1));
            return;
        }
        LOG.info(format!("multiview: cell {} watches {}", cell + 1, stream.as_str().unwrap_or_default()));
        self.0.state.lock().unwrap().refused[cell] = None;
        self.place();
        let refused = match self.0.cells[cell].watch_value(uid, Some(&stream)).await {
            Ok(WatchResult::Ok) => None,
            Ok(result @ WatchResult::Refused { .. }) => {
                LOG.warn(format!("multiview: cell {}: {}", cell + 1, serde_json::to_string(&result).unwrap_or_default()));
                let WatchResult::Refused { message } = result else { unreachable!() };
                Some(message)
            }
            Err(err) => {
                let text = err.js_string();
                LOG.error(&text);
                Some(text)
            }
        };
        if refused.is_some() {
            self.0.state.lock().unwrap().refused[cell] = refused;
            self.changed();
        }
        self.raise_games();
    }

    /// Empties `cell`: it stops watching and its game closes.
    pub fn clear(&self, cell: usize) {
        self.remember_volume(Some(cell));
        self.clear_cell(cell);
    }

    fn clear_cell(&self, cell: usize) {
        {
            let mut state = self.0.state.lock().unwrap();
            if state.zoomed == Some(cell) {
                state.zoomed = None;
            }
            state.request_seq[cell] = 0;
            state.refused[cell] = None;
            state.opened[cell] = None;
            state.volume_pid[cell] = None;
        }
        self.0.cells[cell].stop();
        self.0.parts.dolphin.close_playback_dolphin(CELL_IDS[cell]);
    }

    /// Zooms `cell` to the whole grid, or back.
    pub fn zoom(&self, cell: usize) {
        let zoomed_in = {
            let mut state = self.0.state.lock().unwrap();
            state.zoomed = if state.zoomed == Some(cell) { None } else { Some(cell) };
            if state.zoomed.is_some() {
                state.raise[cell] += 1;
            }
            state.zoomed.is_some()
        };
        LOG.info(format!("multiview: cell {} {}", cell + 1, if zoomed_in { "zoomed in" } else { "zoomed out" }));
        self.place();
        if zoomed_in {
            if let Some(pid) = self.0.parts.dolphin.playback_pid(CELL_IDS[cell]) {
                self.0.window.raise_games(&[pid]);
            }
        }
        self.changed();
    }

    /// A cell's game asked for its zoom or its close (`multiviewRequest`, a new `seq`).
    fn on_status(&self, cell: usize, status: Option<&Value>) {
        if status.is_some() {
            self.raise_new_window(cell);
            self.match_volume(cell);
        }
        let request = status.and_then(|st| st.get("multiviewRequest"));
        let seq = request.and_then(|r| r.get("seq")).and_then(Value::as_u64).unwrap_or(0);
        let action = {
            let mut state = self.0.state.lock().unwrap();
            if status.is_none() {
                state.request_seq[cell] = 0;
                return;
            }
            if seq == state.request_seq[cell] {
                return;
            }
            state.request_seq[cell] = seq;
            if seq == 0 {
                return;
            }
            request.and_then(|r| r.get("action")).and_then(Value::as_str).map(str::to_owned)
        };
        match action.as_deref() {
            Some("zoom") => self.zoom(cell),
            Some("close") => {
                LOG.info(format!("multiview: cell {} closed from its game", cell + 1));
                self.clear(cell);
            }
            _ => {}
        }
    }

    /// A cell's game window opens behind the launcher (Windows gives a new window of a process in the
    /// background no place above the one in front): once it shows, the games go above Multiview. Once per
    /// process (a new one when the cell's engine restarts).
    fn raise_new_window(&self, cell: usize) {
        let Some(pid) = self.0.parts.dolphin.playback_pid(CELL_IDS[cell]) else { return };
        {
            let state = self.0.state.lock().unwrap();
            if state.raised_pid[cell] == Some(pid) || state.layout.is_none() || state.drag.is_some() {
                return;
            }
        }
        match self.0.window.game_window_shown(pid) {
            Some(false) => return,
            Some(true) => LOG.info(format!("multiview: cell {}'s game window showed; the games go on top", cell + 1)),
            None => {}
        }
        self.0.state.lock().unwrap().raised_pid[cell] = Some(pid);
        self.raise_games();
    }

    /// Each cell's game's process, as the engines' manager has them now.
    fn pids(&self) -> [Option<u32>; CELLS] {
        std::array::from_fn(|c| self.0.parts.dolphin.playback_pid(CELL_IDS[c]))
    }

    /// The last opened of the games playing now whose volume is settled (not `except`'s): its cell and
    /// process.
    fn newest_settled(state: &State, pids: &[Option<u32>; CELLS], except: Option<usize>) -> Option<(usize, u32)> {
        (0..CELLS)
            .filter(|&c| Some(c) != except)
            .filter_map(|c| {
                let pid = pids[c]?;
                let (opened, when) = state.opened[c]?;
                (opened == pid && state.volume_pid[c] == Some(pid)).then_some((c, pid, when))
            })
            .max_by_key(|&(_, _, when)| when)
            .map(|(c, pid, _)| (c, pid))
    }

    /// A cell's game takes the mixer volume (Windows' per-app volume) of the game opened before it: the last
    /// opened of the other games playing, or with none, the volume the last one had as it closed. Once per
    /// process, as soon as its sound starts; with nothing to follow it keeps the volume it came with, and
    /// the next one follows that.
    fn match_volume(&self, cell: usize) {
        let pids = self.pids();
        let Some(pid) = pids[cell] else { return };
        let source = {
            let mut state = self.0.state.lock().unwrap();
            if state.volume_pid[cell] == Some(pid) {
                return;
            }
            if state.opened[cell].map(|(p, _)| p) != Some(pid) {
                state.opened_count += 1;
                state.opened[cell] = Some((pid, state.opened_count));
            }
            Self::newest_settled(&state, &pids, Some(cell))
        };
        // Its sound hasn't started (or this platform has no per-app volume): not yet.
        let Some(own) = self.0.window.game_volume(pid) else { return };
        let followed = source.and_then(|(other, other_pid)| self.0.window.game_volume(other_pid).map(|v| (Some(other), v)));
        let target = followed.or_else(|| self.0.state.lock().unwrap().last_volume.map(|v| (None, v)));
        let volume = match target {
            Some((_, volume)) if (volume - own).abs() < 0.001 => volume,
            Some((from, volume)) => {
                if !self.0.window.set_game_volume(pid, volume) {
                    return;
                }
                let from = from.map_or_else(|| "the last closed game's".to_owned(), |c| format!("cell {}'s", c + 1));
                LOG.info(format!("multiview: cell {}'s game's volume {} -> {} ({from})", cell + 1, percent(own), percent(volume)));
                volume
            }
            None => own,
        };
        let mut state = self.0.state.lock().unwrap();
        state.volume_pid[cell] = Some(pid);
        state.last_volume = Some(volume);
    }

    /// Before games close: the volume of the last opened one playing (when it is `only`'s, if given), for
    /// the next game when no other plays.
    fn remember_volume(&self, only: Option<usize>) {
        let pids = self.pids();
        let newest = Self::newest_settled(&self.0.state.lock().unwrap(), &pids, None);
        let Some((cell, pid)) = newest.filter(|&(c, _)| only.is_none_or(|o| o == c)) else { return };
        if let Some(volume) = self.0.window.game_volume(pid) {
            LOG.info(format!("multiview: cell {}'s game closes at volume {}", cell + 1, percent(volume)));
            self.0.state.lock().unwrap().last_volume = Some(volume);
        }
    }

    fn drag_start(&self, uid: Uid, stream: Value, mouse: bool) -> bool {
        let id = {
            let mut state = self.0.state.lock().unwrap();
            if state.layout.is_none() {
                return false;
            }
            state.drag_count += 1;
            state.drag = Some(Drag { uid, stream, hover: None, mouse });
            state.drag_count
        };
        self.0.window.set_above_games(true);
        self.changed();
        // The cell under the pointer, while it lasts; and, with the mouse, the button's release.
        let this = self.clone();
        detach(async move {
            loop {
                tokio::time::sleep(HOVER_POLL).await;
                let hover = this.0.window.cell_at_pointer();
                let up = this.0.window.primary_button_down() == Some(false);
                let (changed, released) = {
                    let mut state = this.0.state.lock().unwrap();
                    if state.drag_count != id {
                        return;
                    }
                    let Some(drag) = state.drag.as_mut() else { return };
                    let changed = drag.hover != hover;
                    drag.hover = hover;
                    (changed, drag.mouse && up)
                };
                if released {
                    // (the page's own end, if it comes, finds no drag)
                    this.drag_end(true, false).await;
                    return;
                }
                if changed {
                    this.changed();
                }
            }
        });
        true
    }

    async fn drag_end(&self, drop: bool, lost: bool) -> Option<usize> {
        let mut drop = drop;
        let mouse = self.0.state.lock().unwrap().drag.as_ref().is_some_and(|d| d.mouse);
        if lost && mouse {
            match self.0.window.primary_button_down() {
                Some(true) => {
                    LOG.info("multiview: the page lost the drag's pointer; the button's release drops it");
                    return None;
                }
                // (let go already: here)
                Some(false) => drop = true,
                None => {}
            }
        }
        let drag = self.0.state.lock().unwrap().drag.take()?;
        let cell = if drop { self.0.window.cell_at_pointer() } else { None };
        self.0.window.set_above_games(false);
        self.changed();
        match cell {
            Some(cell) => self.watch(cell, drag.uid, drag.stream).await,
            None => {
                LOG.info(if drop { "multiview: a drag ended over no cell" } else { "multiview: a drag was cancelled" });
                self.raise_games();
            }
        }
        cell
    }

    /// What the page of Spectate knows: whether the window is open.
    fn page_state(&self) -> Value {
        json!({ "open": self.0.state.lock().unwrap().layout.is_some() })
    }

    /// Something shown changed: the window's page and Spectate's are told.
    fn changed(&self) {
        let view = {
            let state = self.0.state.lock().unwrap();
            let cells: Vec<Value> = self.0.cells.iter().zip(&state.refused).map(|(client, refused)| cell_view(&client.get_state(), refused.as_deref())).collect();
            if state.layout.is_none() {
                return self.0.events.emit(MULTIVIEW_STATE_CHANGED_EVENT, json!({ "state": { "open": false } }));
            }
            json!({
                "cells": cells,
                "dragging": state.drag.is_some(),
                "hover": state.drag.as_ref().and_then(|d| d.hover),
                "zoomed": state.zoomed,
            })
        };
        self.0.window.show(view);
        self.0.events.emit(MULTIVIEW_STATE_CHANGED_EVENT, json!({ "state": self.page_state() }));
    }

    /// A game that ended whole in `cell`: copied to Multiview Replays.
    fn keep_game(&self, cell: usize, stream: &str, path: &str) {
        let root = self.0.parts.settings.get_root_slp_path();
        if root.is_empty() {
            LOG.warn("multiview: no replays folder; the game is not kept");
            return;
        }
        let folder = {
            let mut state = self.0.state.lock().unwrap();
            let entry = self.0.cells[cell].get_state().entry.clone();
            state
                .folders
                .entry(stream.to_owned())
                .or_insert_with(|| {
                    let name = set_folder_name(&chrono::Local::now().format("%Y-%m-%d %H.%M").to_string(), &entry);
                    ppo_common::node_path::join(&[&root, REPLAYS_FOLDER, &name])
                })
                .clone()
        };
        let place = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let target = ppo_common::node_path::join(&[&folder, &format!("Game {place}.brep")]);
        let source = path.to_owned();
        detach(async move {
            let copied = async {
                ppo_common::fs_stat::create_dir_all_async(&folder).await?;
                tokio::fs::copy(&source, &target).await
            };
            match copied.await {
                Ok(_) => LOG.info(format!("multiview: kept {target}")),
                Err(err) => LOG.warn(format!("multiview: could not keep {target}: {err}")),
            }
        });
    }
}

/// A mixer volume as the mixer shows it (`44`).
fn percent(volume: f32) -> String {
    format!("{:.0}", volume * 100.0)
}

/// A cell as the window's page draws it: empty (with why its last game was refused, if it was), or its
/// players' names (teams: joined).
fn cell_view(state: &SpectateState, refused: Option<&str>) -> Value {
    // (a game its engine couldn't start leaves its watch at Error: the cell is empty, with why)
    if matches!(state.status, SpectateStatus::Idle | SpectateStatus::Error) {
        return match refused.filter(|r| !r.is_empty()) {
            Some(message) => json!({ "filled": false, "message": message }),
            None => json!({ "filled": false }),
        };
    }
    json!({ "filled": true, "names": sides(&state.entry).join(" vs ") })
}

/// The players' names by side: each team joined with " & ", or each player alone.
fn sides(entry: &Value) -> Vec<String> {
    let players = entry.get("players").and_then(Value::as_array).cloned().unwrap_or_default();
    let teams = entry.get("isTeams").and_then(Value::as_bool).unwrap_or(false);
    let name = |p: &Value| p.get("displayName").and_then(Value::as_str).unwrap_or_default().to_owned();
    if !teams {
        return players.iter().map(name).collect();
    }
    let mut sides: Vec<(String, Vec<String>)> = Vec::new();
    for p in &players {
        let team = p.get("teamId").map(Value::to_string).unwrap_or_default();
        match sides.iter_mut().find(|(t, _)| *t == team) {
            Some((_, names)) => names.push(name(p)),
            None => sides.push((team, vec![name(p)])),
        }
    }
    sides.into_iter().map(|(_, names)| names.join(" & ")).collect()
}

/// A set's folder in Multiview Replays: when it was first kept, then who played (`2026-12-17 19.05 A vs B`).
/// Characters no file system takes are left out.
pub fn set_folder_name(when: &str, entry: &Value) -> String {
    let who = sides(entry).join(" vs ");
    let name = if who.is_empty() { when.to_owned() } else { format!("{when} {who}") };
    let clean: String = name.chars().filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control()).collect();
    clean.trim_end_matches(['.', ' ']).chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{SpectateDolphin, SpectateSettings};
    use futures::future::BoxFuture;
    use ppo_ipc::{EventSink, IpcResult};

    #[derive(Default)]
    struct World {
        windows: HashMap<String, Option<Value>>,
        closed: Vec<String>,
        above: Vec<bool>,
        shown: Vec<Value>,
        pids: HashMap<String, u32>,
        window_shown: bool,
        raised: Vec<Vec<u32>>,
        /// Each process's mixer volume, once its sound started.
        volumes: HashMap<u32, f32>,
        /// The cell under the pointer, and the mouse button as the app reads it.
        pointer_cell: Option<usize>,
        button: Option<bool>,
    }

    #[derive(Clone, Default)]
    struct Stand(Arc<Mutex<World>>);

    impl SpectateDolphin for Stand {
        fn spectate_dir(&self) -> IpcResult<String> {
            Ok(std::env::temp_dir().join("ppo-multiview-test").to_string_lossy().into_owned())
        }
        fn netplay_online_dir(&self) -> IpcResult<String> {
            self.spectate_dir()
        }
        fn write_playback_chat(&self, _id: &str, _chat: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
            Box::pin(async { Ok(false) })
        }
        fn write_playback_spectators(&self, _id: &str, _list: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
            Box::pin(async { Ok(false) })
        }
        fn launch_playback_dolphin(&self, _id: &str, _comm: Value, _release: Option<String>) -> BoxFuture<'static, IpcResult<()>> {
            Box::pin(async { Ok(()) })
        }
        fn playback_status(&self, _id: &str) -> BoxFuture<'static, Option<Value>> {
            Box::pin(async { None })
        }
        fn is_playback_open(&self, _id: &str) -> bool {
            false
        }
        fn close_playback_dolphin(&self, id: &str) {
            self.0.lock().unwrap().closed.push(id.to_owned());
        }
        fn set_playback_window(&self, id: &str, window: Option<Value>) -> BoxFuture<'static, ()> {
            self.0.lock().unwrap().windows.insert(id.to_owned(), window);
            Box::pin(async {})
        }
        fn playback_pid(&self, id: &str) -> Option<u32> {
            self.0.lock().unwrap().pids.get(id).copied()
        }
    }

    impl SpectateSettings for Stand {
        fn get_disable_chat(&self) -> bool {
            true
        }
        fn get_close_dolphin_after_spectating(&self) -> bool {
            true
        }
        fn on_disable_chat_change(&self, _listener: Box<dyn Fn() + Send + Sync>) {}
    }

    impl MultiviewWindow for Stand {
        fn open(&self) {}
        fn cell_at_pointer(&self) -> Option<usize> {
            self.0.lock().unwrap().pointer_cell
        }
        fn primary_button_down(&self) -> Option<bool> {
            self.0.lock().unwrap().button
        }
        fn set_above_games(&self, above: bool) {
            self.0.lock().unwrap().above.push(above);
        }
        fn show(&self, view: Value) {
            self.0.lock().unwrap().shown.push(view);
        }
        fn raise_games(&self, pids: &[u32]) -> bool {
            self.0.lock().unwrap().raised.push(pids.to_vec());
            true
        }
        fn game_window_shown(&self, _pid: u32) -> Option<bool> {
            Some(self.0.lock().unwrap().window_shown)
        }
        fn game_volume(&self, pid: u32) -> Option<f32> {
            self.0.lock().unwrap().volumes.get(&pid).copied()
        }
        fn set_game_volume(&self, pid: u32, volume: f32) -> bool {
            self.0.lock().unwrap().volumes.get_mut(&pid).map(|v| *v = volume).is_some()
        }
    }

    struct NoEvents;
    impl EventSink for NoEvents {
        fn emit(&self, _channel: &str, _payload: Value) {}
    }

    fn multiview(stand: &Stand) -> Multiview {
        let parts = Parts {
            base_url: "http://127.0.0.1:9".into(),
            user_agent: "test".into(),
            session_token: Arc::new(|_| Box::pin(async { None })),
            dolphin: Arc::new(stand.clone()),
            settings: Arc::new(stand.clone()),
            http: None,
        };
        setup(&mut Registry::new(), Events::new(Arc::new(NoEvents)), parts, Arc::new(stand.clone()))
    }

    fn rect(x: i32) -> Rect {
        Rect { x, y: 10, width: 100, height: 50 }
    }

    fn layout() -> Layout {
        Layout { cells: [rect(0), rect(110), rect(220), rect(330)], grid: Rect { x: 0, y: 10, width: 430, height: 110 } }
    }

    /// Lets the detached writes run.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn cells_are_placed_zoomed_and_closed() {
        let stand = Stand::default();
        let m = multiview(&stand);
        m.set_cells(Some(layout()));
        settle().await;
        {
            let w = stand.0.lock().unwrap();
            let second = w.windows["multiview-2"].clone().unwrap();
            assert_eq!(second, json!({ "x": 110, "y": 10, "width": 100, "height": 50, "raise": 0, "multiview": true, "zoomed": false }));
            assert!(w.shown.last().unwrap()["cells"].as_array().unwrap().iter().all(|c| c["filled"] == false));
        }
        // The game's own zoom button (a new seq): the whole grid, on top.
        m.on_status(1, Some(&json!({ "multiviewRequest": { "seq": 1, "action": "zoom" } })));
        settle().await;
        assert_eq!(
            stand.0.lock().unwrap().windows["multiview-2"].clone().unwrap(),
            json!({ "x": 0, "y": 10, "width": 430, "height": 110, "raise": 1, "multiview": true, "zoomed": true })
        );
        // The same status read again: nothing more.
        m.on_status(1, Some(&json!({ "multiviewRequest": { "seq": 1, "action": "zoom" } })));
        settle().await;
        assert_eq!(stand.0.lock().unwrap().windows["multiview-2"].as_ref().unwrap()["zoomed"], true);
        // Its close: back out of the zoom, its game closed.
        m.on_status(1, Some(&json!({ "multiviewRequest": { "seq": 2, "action": "close" } })));
        settle().await;
        {
            let w = stand.0.lock().unwrap();
            assert_eq!(w.closed, vec!["multiview-2".to_owned()]);
        }
        m.zoom(0);
        m.set_cells(None);
        settle().await;
        let w = stand.0.lock().unwrap();
        // The window closed: every cell's game closed, every window file gone.
        assert_eq!(w.closed.len(), 1 + CELLS);
        assert!(w.windows.values().all(Option::is_none));
    }

    fn dragging(m: &Multiview) -> bool {
        m.0.state.lock().unwrap().drag.is_some()
    }

    /// The cells the game was put in (here the test's server refuses it: its message stays in the cell).
    fn tried(m: &Multiview) -> Vec<usize> {
        m.0.state.lock().unwrap().refused.iter().enumerate().filter(|(_, r)| r.is_some()).map(|(c, _)| c).collect()
    }

    #[tokio::test]
    async fn a_mouse_drag_the_page_lost_drops_at_the_buttons_release() {
        let stand = Stand::default();
        let m = multiview(&stand);
        m.set_cells(Some(layout()));
        {
            let mut w = stand.0.lock().unwrap();
            w.button = Some(true);
            w.pointer_cell = Some(2);
        }
        assert!(m.drag_start(Uid::of(&json!({ "uid": "u1" }), "uid"), json!("s1"), true));
        // The page lost the pointer (a game's window took the focus) with the button still held: still dragged,
        // Multiview still above the games.
        assert_eq!(m.drag_end(false, true).await, None);
        tokio::time::sleep(HOVER_POLL * 3).await;
        assert!(dragging(&m));
        assert_eq!(stand.0.lock().unwrap().above, vec![true]);
        // Let go over cell 3: the game goes there.
        stand.0.lock().unwrap().button = Some(false);
        tokio::time::sleep(HOVER_POLL * 4).await;
        assert!(!dragging(&m));
        assert_eq!(stand.0.lock().unwrap().above, vec![true, false]);
        assert_eq!(tried(&m), vec![2]);
        // The page's own end after it: nothing more.
        assert_eq!(m.drag_end(true, false).await, None);
    }

    #[tokio::test]
    async fn a_lost_drag_already_let_go_drops_and_one_without_a_button_is_cancelled() {
        let stand = Stand::default();
        let m = multiview(&stand);
        m.set_cells(Some(layout()));
        let uid = Uid::of(&json!({ "uid": "u1" }), "uid");
        {
            let mut w = stand.0.lock().unwrap();
            w.button = Some(false);
            w.pointer_cell = Some(1);
        }
        assert!(m.drag_start(uid.clone(), json!("s1"), true));
        assert_eq!(m.drag_end(false, true).await, Some(1));
        // Where the app can't read the button, a lost pointer cancels the drag.
        stand.0.lock().unwrap().button = None;
        assert!(m.drag_start(uid, json!("s2"), true));
        assert_eq!(m.drag_end(false, true).await, None);
        assert!(!dragging(&m));
        assert_eq!(tried(&m), vec![1]);
    }

    #[tokio::test]
    async fn a_drag_not_with_the_mouse_waits_for_the_page() {
        let stand = Stand::default();
        let m = multiview(&stand);
        m.set_cells(Some(layout()));
        {
            let mut w = stand.0.lock().unwrap();
            w.button = Some(false);
            w.pointer_cell = Some(0);
        }
        // A pen's drag: the mouse's button is up all along, the drag goes on until the page ends it.
        assert!(m.drag_start(Uid::of(&json!({ "uid": "u1" }), "uid"), json!("s1"), false));
        tokio::time::sleep(HOVER_POLL * 3).await;
        assert!(dragging(&m));
        assert_eq!(m.drag_end(false, true).await, None);
        assert!(!dragging(&m));
    }

    #[tokio::test]
    async fn a_game_window_goes_on_top_once_it_shows() {
        let stand = Stand::default();
        let m = multiview(&stand);
        m.set_cells(Some(layout()));
        let status = json!({});
        // Its process runs, its window isn't there yet: nothing raised.
        stand.0.lock().unwrap().pids.insert("multiview-3".to_owned(), 41);
        m.on_status(2, Some(&status));
        assert!(stand.0.lock().unwrap().raised.is_empty());
        // The window shows: raised, once.
        stand.0.lock().unwrap().window_shown = true;
        m.on_status(2, Some(&status));
        m.on_status(2, Some(&status));
        assert_eq!(stand.0.lock().unwrap().raised.len(), 1);
        // A new process for the cell (its engine restarted): raised again.
        stand.0.lock().unwrap().pids.insert("multiview-3".to_owned(), 42);
        m.on_status(2, Some(&status));
        assert_eq!(stand.0.lock().unwrap().raised.len(), 2);
    }

    #[tokio::test]
    async fn a_new_game_takes_the_last_opened_games_volume() {
        let stand = Stand::default();
        let m = multiview(&stand);
        m.set_cells(Some(layout()));
        let status = json!({});
        let start = |cell: usize, pid: u32| {
            stand.0.lock().unwrap().pids.insert(CELL_IDS[cell].to_owned(), pid);
        };
        let sound = |pid: u32, volume: f32| {
            stand.0.lock().unwrap().volumes.insert(pid, volume);
        };
        let volume = |pid: u32| stand.0.lock().unwrap().volumes[&pid];
        // The first game: nothing to follow, it keeps its own.
        start(0, 41);
        sound(41, 0.8);
        m.on_status(0, Some(&status));
        assert_eq!(volume(41), 0.8);
        // Turned down in the mixer; the second game takes it once its sound starts.
        sound(41, 0.44);
        start(1, 42);
        m.on_status(1, Some(&status));
        sound(42, 1.0);
        m.on_status(1, Some(&status));
        assert_eq!(volume(42), 0.44);
        // Once per process: turned up again, it stays.
        sound(42, 0.6);
        m.on_status(1, Some(&status));
        assert_eq!(volume(42), 0.6);
        // The third follows the second (the last opened), not the first.
        start(2, 43);
        sound(43, 1.0);
        m.on_status(2, Some(&status));
        assert_eq!(volume(43), 0.6);
        // The window closes with the third at 0.3: the next game, with none playing, takes 0.3.
        sound(43, 0.3);
        m.set_cells(None);
        stand.0.lock().unwrap().pids.clear();
        m.set_cells(Some(layout()));
        start(3, 50);
        sound(50, 1.0);
        m.on_status(3, Some(&status));
        assert_eq!(volume(50), 0.3);
        // A cell closed from its game: the last opened still playing is followed.
        start(0, 51);
        sound(51, 1.0);
        m.on_status(0, Some(&status));
        assert_eq!(volume(51), 0.3);
        sound(51, 0.7);
        sound(50, 0.2);
        m.clear(0);
        stand.0.lock().unwrap().pids.remove(CELL_IDS[0]);
        start(1, 52);
        sound(52, 1.0);
        m.on_status(1, Some(&status));
        assert_eq!(volume(52), 0.2);
    }

    #[test]
    fn a_refused_game_says_why_in_its_empty_cell() {
        let idle = SpectateState::idle();
        assert_eq!(cell_view(&idle, None), json!({ "filled": false }));
        assert_eq!(cell_view(&idle, Some("")), json!({ "filled": false }));
        assert_eq!(cell_view(&idle, Some("No.")), json!({ "filled": false, "message": "No." }));
        // Its engine couldn't start it (no SD card): the watch is left at Error with the stream, still empty.
        let mut failed = SpectateState::idle();
        failed.status = SpectateStatus::Error;
        failed.stream = Some("s1".into());
        assert_eq!(cell_view(&failed, Some("No card.")), json!({ "filled": false, "message": "No card." }));
    }

    #[test]
    fn folder_names_sides_and_clean_characters() {
        let entry = json!({ "isTeams": false, "players": [{ "displayName": "A/b" }, { "displayName": "C?" }] });
        assert_eq!(set_folder_name("2026-12-17 19.05", &entry), "2026-12-17 19.05 Ab vs C");
        let teams = json!({ "isTeams": true, "players": [
            { "displayName": "A", "teamId": 0 }, { "displayName": "B", "teamId": 1 },
            { "displayName": "C", "teamId": 0 }, { "displayName": "D", "teamId": 1 }
        ] });
        assert_eq!(set_folder_name("t", &teams), "t A & C vs B & D");
        assert_eq!(set_folder_name("t", &Value::Null), "t");
    }
}
