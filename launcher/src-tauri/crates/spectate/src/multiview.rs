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
//! starts and ends, and the cell is the one under the pointer as it ends.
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
/// `{ uid, stream }` → `{ open: boolean }`: a Spectate row is dragged (nothing when the window is not open).
pub const MULTIVIEW_DRAG_START: &str = "multiview_dragStart";
/// `{ uid, drop }` → `{ cell: number | null }`: the drag is over; with `drop`, its game goes to the cell under
/// the pointer (0-3), if any.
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
    /// Above the games (a row is dragged: its cells show where it goes), or back below them.
    fn set_above_games(&self, above: bool);
    /// What its page shows (the cells, the drag).
    fn show(&self, view: Value);
    /// Puts the windows of these processes above it, the last on top, without the keyboard. False when this
    /// platform leaves it to the games themselves (they raise their own windows when their file says so).
    fn raise_games(&self, pids: &[u32]) -> bool;
    /// Whether the process `pid` shows a window yet, where the launcher raises the games itself (else None).
    fn game_window_shown(&self, pid: u32) -> Option<bool>;
}

struct Drag {
    uid: Uid,
    stream: Value,
    hover: Option<usize>,
}

#[derive(Default)]
struct State {
    layout: Option<Layout>,
    zoomed: Option<usize>,
    /// Each cell's raise count (its window goes on top when it changes).
    raise: [u64; CELLS],
    drag: Option<Drag>,
    /// Each cell's game's last `multiviewRequest.seq` (0: none since it started).
    request_seq: [u64; CELLS],
    /// Multiview Replays' folder of each stream (set) watched.
    folders: HashMap<String, String>,
    /// The process of each cell's game whose window was put above Multiview once it showed.
    raised_pid: [Option<u32>; CELLS],
    /// Why each cell's last game was refused (its message shows in the empty cell).
    refused: [Option<String>; CELLS],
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
            let open = m.drag_start(Uid::of(&payload, "uid"), payload.get("stream").cloned().unwrap_or(Value::Null));
            Ok(json!({ "open": open }))
        }
    });
    let m = multiview.clone();
    handle(registry, MULTIVIEW_DRAG_END, move |payload: Value| {
        let m = m.clone();
        async move {
            let drop = payload.get("drop").and_then(Value::as_bool).unwrap_or(false);
            Ok(json!({ "cell": m.drag_end(drop).await }))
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
            for cell in 0..CELLS {
                self.clear(cell);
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
    /// stays there.
    pub async fn watch(&self, cell: usize, uid: Uid, stream: Value) {
        if cell >= CELLS {
            return;
        }
        let elsewhere = self.0.cells.iter().position(|c| {
            let st = c.get_state();
            st.status != SpectateStatus::Idle && st.stream.as_deref().is_some_and(|s| Some(s) == stream.as_str())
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
        {
            let mut state = self.0.state.lock().unwrap();
            if state.zoomed == Some(cell) {
                state.zoomed = None;
            }
            state.request_seq[cell] = 0;
            state.refused[cell] = None;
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

    fn drag_start(&self, uid: Uid, stream: Value) -> bool {
        {
            let mut state = self.0.state.lock().unwrap();
            if state.layout.is_none() {
                return false;
            }
            state.drag = Some(Drag { uid, stream, hover: None });
        }
        self.0.window.set_above_games(true);
        self.changed();
        // The cell under the pointer, while it lasts.
        let this = self.clone();
        detach(async move {
            loop {
                tokio::time::sleep(HOVER_POLL).await;
                let hover = this.0.window.cell_at_pointer();
                let changed = {
                    let mut state = this.0.state.lock().unwrap();
                    let Some(drag) = state.drag.as_mut() else { return };
                    let changed = drag.hover != hover;
                    drag.hover = hover;
                    changed
                };
                if changed {
                    this.changed();
                }
            }
        });
        true
    }

    async fn drag_end(&self, drop: bool) -> Option<usize> {
        let drag = self.0.state.lock().unwrap().drag.take()?;
        let cell = if drop { self.0.window.cell_at_pointer() } else { None };
        self.0.window.set_above_games(false);
        self.changed();
        match cell {
            Some(cell) => self.watch(cell, drag.uid, drag.stream).await,
            None => self.raise_games(),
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
                tokio::fs::create_dir_all(&folder).await?;
                tokio::fs::copy(&source, &target).await
            };
            match copied.await {
                Ok(_) => LOG.info(format!("multiview: kept {target}")),
                Err(err) => LOG.warn(format!("multiview: could not keep {target}: {err}")),
            }
        });
    }
}

/// A cell as the window's page draws it: empty (with why its last game was refused, if it was), or its
/// players' names (teams: joined).
fn cell_view(state: &SpectateState, refused: Option<&str>) -> Value {
    if state.status == SpectateStatus::Idle {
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
            None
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

    #[test]
    fn a_refused_game_says_why_in_its_empty_cell() {
        let idle = SpectateState::idle();
        assert_eq!(cell_view(&idle, None), json!({ "filled": false }));
        assert_eq!(cell_view(&idle, Some("")), json!({ "filled": false }));
        assert_eq!(cell_view(&idle, Some("No.")), json!({ "filled": false, "message": "No." }));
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
