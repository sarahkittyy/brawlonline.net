# Multiview

Status (2026-12-16): proposal, nothing built. It came from a board card about streaming several games at once, and from a tournament caster's quad stream (today he puts four players' Twitch streams in a 2×2 grid with a multi-stream web page and lays four small scoreboards of his own over it).

## 0. Decided (Sarah, 2026-12-16)

- The window is called **Multiview**. It sits on any monitor and takes games dragged in from the Spectate list.
- At most **4** games, a **2×2** grid.
- A game dropped on a cell that already shows a game **replaces** it.
- A cell **follows its set**: the set's next game plays in the same cell.
- **No Auto play** in Multiview. When the set is over, the cell plays it to its end and stays there (§2.3).
- Every game shown in Multiview has its replay **saved automatically**, under **Multiview Replays**.
- **No automatic rendering.** The caster edits his commentary over the replays later. The existing render (§4) stays available to him by hand.
- A **zoom** button per cell: that game fills the window while the other games keep running behind it.
- Emissary gets a **Background Audio** setting, off by default (§5).

## 1. What exists today

- `launcher/src-tauri/crates/spectate/src/spectate_client.rs`: one client with one `current: Option<Arc<Watch>>`. A `Watch` is already self-contained (its stream, its folder, its file queue, its comm file's `commandId`), but the client's dependencies (`play`, `playback_status`, `is_playback_open`, `close_playback`) talk to one playback window.
- The Dolphin manager already keeps several playback instances (`playback_dolphin_instances`, `playback_count()`); renders run beside a watched game.
- Emissary's playback program runs from one portable root, `<emissary-recomp>/playback/` with one `UserData` (`emissary.rs` `playback_root`, `playback_user_data`). Two copies would share settings, saves and logs.
- Spectated games are written to `<playback User folder>/Spectate/<stream>/<place>.brep` and that folder is cleared at every launcher start (`spectate/src/setup.rs`); they are a cache, not replays. A game joined mid-way is still complete (the watcher catches up from its first frame); a set's games from before the drop are not downloaded (`spectating.md` §6.2), and the server keeps a stream for 10 minutes.
- One engine can't show two games: the recomp's guest memory sits at a fixed address chosen at build time (`kFixedFlatGuestBase`, `wiicompiled/runtime/include/guest_flat_memory.h`), and Dolphin runs one console per process. So a Multiview cell is its own playback process.

## 2. The window

### 2.1 Layout

A second launcher window (Tauri web view). Four 16:9 cells, empty ones showing a drop target. It can be made full screen (F11 / a button), and remembers its monitor, size and place.

Each cell has, on hover: zoom, clear (X), and a speaker (the cell whose game you hear, §2.5).

### 2.2 Dragging in

- Drag a Spectate row from the main window onto a cell: the cell watches that stream.
- Drop on a cell with a game: replaces it (the old game's replay so far stays saved).
- Drag one cell onto another: swaps them (only their places change; nothing restarts).
- A Spectate row already in a cell is marked as such in the list (as "Watching" is today).
- While anything is being dragged, every cell shows its drop target above the game, so the game's own window doesn't swallow the drop (§3).
- Later, when tournaments are on main: sets dragged from a bracket.

### 2.3 Following a set, and its end

A cell is a stream, as a Spectate watch is: the set's next game follows on ("The next game starts soon" between games). At the stream's end the cell holds the last frame with the result and stays there, never closing on its own and never picking another game. Clear it with X or drop another game on it.

### 2.4 Zoom

The zoom button makes that cell fill the window; the same button or Esc puts it back. The other games keep running and saving behind it (not minimized: a minimized recomp window leaks memory, `reference-recomp-minimized-leak`), and the zoomed game gets the sound.

### 2.5 Sound

One cell is heard at a time: the speaker on a cell picks it, and zooming picks the zoomed one. The others are muted. Multiview decides this itself, whatever the Background Audio setting (§5), because the window in focus is Multiview, not the game.

### 2.6 Scoreboards

Open (§7): a small scoreboard per cell (names, flags, set score, game number) drawn by the launcher from `/v1/live`. Four 16:9 cells fill a 16:9 screen exactly, so a scoreboard either sits over its game or the cells shrink to leave a strip.

## 3. Games inside the cells

- **Windows:** each cell's game window becomes a child window of the Multiview window (created with Multiview as its parent, or `SetParent` after start), borderless, sized to the cell. Capturing the Multiview window in OBS then captures all four. Drop targets during a drag are a transparent layer above the children.
- **macOS and Linux:** a window can't be put inside another program's window. Borderless game windows sit over the cells and move and resize with Multiview.
- Both engines get a launch option for a borderless window at a given place and size (and on Windows, a parent window), with no hotkeys that would steal the caster's keys and no on-screen controls except what a cell needs.

## 4. Replays

- Every game a cell shows is kept: its `.brep` goes to `<Replays folder>/Multiview Replays/<date> <player> vs <player>/Game N.brep` once the game ends (the file is already complete by then). A game cut short is kept as far as it came.
- They show in the Replays page under that folder, and play and render like any replay. Rendering stays by hand: the existing headless render (MP4, 720p default up to 1440p, music on or off; `highlights.md` §4-5).

## 5. Background Audio

Emissary setting, off by default: off mutes the game while its window isn't in focus. Neither our Dolphin nor the recomp has this today (Dolphin only has pause on focus loss). Multiview sets each cell's sound itself (§2.5).

## 6. Build order

1. Spectate client: several watches at once, each with its own playback window (Dolphin) or its own Emissary playback root, and `UserData` per copy.
2. Emissary and Dolphin: the cell launch option (place, size, parent, no window frame) and Background Audio.
3. The Multiview window: cells, drag in, replace, swap, clear, zoom, sound.
4. Multiview Replays.
5. Scoreboards, once §7 is answered.
6. Bracket drag, once tournaments are on main.

The cross-window drag (main window to Multiview) and child windows from another process are tried first, on Windows and macOS, before the rest is built on them.

## 7. Open

- When a set is over: the cell holds its last frame (§2.3) is the reading taken; confirm.
- Spectate's own click: it stays click-to-switch, and Multiview is the way to watch several games (no separate "open in a new window" on the row) is the reading taken; confirm.
- Scoreboards: over the game, or shrunken cells with a strip; and whether the caster wants ours at all.
- The caster's PC: four games plus OBS on one PC.
