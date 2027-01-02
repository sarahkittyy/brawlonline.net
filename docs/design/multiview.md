# Multiview

Status (2026-12-16): built (launcher, Dolphin, EmissaryRecomp), not yet in a release. It came from a board card about streaming several games at once, and from a tournament caster's quad stream (today he puts four players' Twitch streams in a 2×2 grid with a multi-stream web page and lays four small scoreboards of his own over it).

## 0. Decided (Sarah, 2026-12-16)

- The window is called **Multiview**. It sits on any monitor and takes games dragged in from the Spectate list.
- At most **4** games, a **2×2** grid.
- A game dropped on a cell that already shows a game **replaces** it.
- A cell **follows its set**: the set's next game plays in the same cell.
- **No Auto play** in Multiview. When the set is over, the cell plays it to its end and stays there (§2.3).
- Every game shown in Multiview has its replay **saved automatically**, under **Multiview Replays** (since 2026-12-24 with the other spectated games, §4).
- **No automatic rendering.** The caster edits his commentary over the replays later. The existing render (§4) stays available to him by hand.
- A **zoom** button per cell: that game fills the window while the other games keep running behind it.
- A **Background Audio** setting, on by default, for Emissary and Dolphin alike (§5).
- **Focus and sound:** the game whose window is in focus is heard; the other cells are silent. A click on a game that isn't in focus only focuses it; a click on the game in focus pauses it, as before.
- Spectate's own click stays click-to-switch in the one playback window; Multiview is the way to watch several games.

## 1. What it is made of

- One engine can't show two games: the recomp's guest memory sits at a fixed address chosen at build time (`kFixedFlatGuestBase`, `wiicompiled/runtime/include/guest_flat_memory.h`), and Dolphin runs one console per process. So a Multiview cell is its own playback process, and the games' windows are the engines' own, laid over the Multiview window's cells.
- `launcher/src-tauri/crates/spectate/src/multiview.rs`: four cells, each a `SpectateClient` of its own (as the main one, made by `setup.rs` `Parts`), each with its own spectator chat. A cell plays in the playback instance `multiview-<n>` and writes its games to `<playback User folder>/Spectate/multiview-<n>/<stream>/`. It never closes at a set's end and never plays on (no `closeOnEnd`, no Auto play).
- Emissary: each cell has a portable root of its own, `<emissary-recomp>/multiview-<n>/` with its own `UserData` (`emissary.rs` `EMISSARY_MULTIVIEW_FOLDERS`, `prepare_for_playback_in`), seeded from the player's as the playback root is. Dolphin cells share the playback User folder (several Dolphins on one User folder; nothing of a cell's is kept).
- `launcher/src-tauri/app/src/multiview_window.rs`: the window (Tauri), a small page of its own making with no bridge: four cells with a gap of 6 page pixels, an empty one showing a screen-with-plus icon, a filled one its players' names (seen only while a row is dragged, when Multiview is above the games). The page is told what to show by a script (`show(view)`), every change and once a second.

## 2. The window

### 2.1 Opening it

Home > Spectate's **Multiview** button opens it (pressed while it is open), 1280×720 on the main screen. Closing it stops every cell and closes their games; closing the launcher's main window closes it too.

### 2.2 Dragging in

- A Spectate row (or the featured game) dragged with the mouse from the main window onto a cell: the cell watches that stream. The drag is the page's pointer, held by the row (`use_multiview.ts`), not the system's drag and drop (two web views of two windows); the cell is the one under the pointer when the button is let go, read by the app (`cursor_position`).
- While a row is dragged Multiview is above every window (always on top), so its cells show and the one under the pointer lights up (polled every 50 ms). After the drop it goes back under the games.
- The page can lose the pointer before the button is let go: a cell's game window that opens during the next drag takes the focus (the launcher started it, so Windows lets it), and the drag got `pointercancel`. With the mouse on Windows the app reads the button itself (`GetAsyncKeyState`, the physical primary button) in the same 50 ms poll: its release drops the game on the cell under the pointer, whichever of that and the page's `pointerup` comes first. The page reports a lost pointer (`pointercancel`, `lostpointercapture`) as `lost` instead of a cancel; where the app can't read the button (macOS, Linux) or the drag isn't the mouse's, a lost pointer still cancels. Each drag that ends on no cell is logged ("a drag ended over no cell" / "was cancelled").
- While a row is pressed the browser's own drag is refused (`dragstart` prevented): the rows' pictures (stage, characters' icons, flags) are images, which drag by default, and that drag took the pointer (`pointercancel`) before the 6 px a row's drag needs, so a press on a picture never dragged. Text selection is off while dragging.
- A drop on a cell with a game replaces it (the same playback process switches stream). A stream already in another cell stays there.
- A game the cell can't play (its mod's card missing, the game over) leaves the cell empty with the refusal's message at its bottom, until the cell watches another game or is cleared. Its watch is left at Error with the stream set; that neither fills the cell nor holds the stream, so the game can be dropped on another cell.
- A drag needs 6 px of movement; less is the row's click (watch in the playback window, as before).
- Not built: dragging one cell onto another (a game's window covers its cell, so there is nothing of Multiview's to grab).

### 2.3 Following a set, and its end

A cell is a stream, as a Spectate watch is: the set's next game follows on. At the stream's end the game plays to its end and holds there, never closing on its own and never picking another game. Clear it with its close button, or drop another game on it.

### 2.4 The cells' buttons, zoom

The buttons are on each game's own overlay (top left, shown after the mouse moves, as the seek bar is): zoom in / zoom out and close. They are asked for through the game's status (`multiviewRequest: {seq, action}`, ReplayPlayback.h), which the cell reads every time it reads the status.

Zoom puts that cell's game over the whole grid, above the others, which keep running (and saving) behind it.

### 2.5 Placement and z-order

Each cell's game reads `<comm>.window.json` (`ReplayPlayback.h` `WindowPlacement`: `x, y, width, height`, `raise`, `multiview`, `zoomed`), written by the launcher before the game starts and again whenever the window moves or is resized (also for a cell whose game isn't open yet: it opens there).

- Units: physical pixels on Windows and Linux, points on macOS.
- `multiview`: the window has no frame (Dolphin: `Qt::FramelessWindowHint`, render-to-main ignored; recomp: `SDL_SetWindowBordered(false)`), and its place is never saved as the window's own.
- It opens there, never fullscreen first: Dolphin's cell game window is placed as it is first shown, and Dolphin's main window (the game list) is never shown in a cell. The recomp's cell UserData gets the player's Config.toml copied in at every start, so the launcher then sets its `[video]` `display_mode = "windowed"` and `window_x`, `window_y`, `window_width`, `window_height` to the cell's rectangle (`multiview_window_config`, `emissary_launch.rs` `write_multiview_window`); before, the game opened in the player's display mode (borderless fullscreen by default) until its overlay placed it.
- `raise`: a count; when it changes the game puts its window on top without taking the keyboard.
- Windows: when Multiview gets the keyboard the launcher itself puts the games' windows (found by process id) back above it, the zoomed one last. Elsewhere the games do it themselves from `raise`.
- Windows: also whenever Windows puts Multiview's window up the z-order (its `WM_WINDOWPOSCHANGED` without `SWP_NOZORDER`, `multiview_window.rs` `follow_raises`). A click on its title bar to move it, or on its edge to size it, brings it to the front even when it already has the keyboard, and no focus event comes then: the games were left under it. While a Spectate row is dragged it is on top on purpose and this does nothing.
- Windows: a cell's game window opens behind the launcher (Windows gives no place in front to a new window of a process in the background), so the launcher also puts the games on top as soon as a cell's new game process shows its window (checked at each status read; once per process). Its raise goes through the topmost band and back out (`HWND_TOPMOST`, then `HWND_NOTOPMOST`): `HWND_TOP` alone left the game under the window in front.
- Not built: minimizing Multiview leaves the games where they are.

### 2.6 Scoreboards

Open (§7): a small scoreboard per cell (names, flags, set score, game number) drawn by the launcher from `/v1/live`.

### 2.7 Load, and the recomp a cell needs

Four games at once must not take the PC over (board card, 2026-12-16: four EmissaryRecomp cells, each at the player's 1080-line render, MSAA 4x and 240 fps frame interpolation in a ~640x360 window, while all four caught up to live at full speed; the launcher's own process got no CPU for 3 s).

- A cell renders at its window's size, which follows a zoom: the recomp's cell Config.toml gets `resolution_multiplier = 0` and `frame_interpolation_fps = 0` (`multiview_window_config`); a Dolphin cell is started with `-C Graphics.Settings.InternalResolution=0` (Auto). MSAA and the rest stay the player's.
- A cell's game process starts below normal priority (`SpawnOptions.below_normal`, both engines). The recomp raises itself above normal at its start unless it was started below normal, so the catch-ups no longer starve the launcher, the desktop or OBS; they still take every spare core.
- Only an EmissaryRecomp that places itself in its cell plays one (feature `multiview`, its log line "Multiview: the window at", v0.7.25 on). An older one ignored `<comm>.window.json` and opened an ordinary framed window at the cell's rectangle (from its Config.toml), movable and at least 640x480; with it the cell plays in Dolphin ("Playing back in Dolphin, not EmissaryRecomp: ... can't play a Multiview cell"), and Play or Update brings the newer recomp. Playback never waits for a download (§1).

## 3. Sound and focus

- **Background Audio** (§5) off: a game is silent while its window isn't in focus.
- A Multiview cell is silent while its window isn't in focus whatever the setting: the game in focus is the one heard, the others are silent.
- A cell's game window opens without taking the keyboard, so a game dropped on a cell is silent until it is clicked, and the game that was heard stays heard (board card, 2026-12-17). The launcher starts the engines from the foreground, so Windows let each new window take the keyboard: every new game was heard about 250 ms after it opened. Dolphin: `Qt::WA_ShowWithoutActivating` on the cell's render widget (SW_SHOWNOACTIVATE). EmissaryRecomp: the launcher sets `AURORA_SHOW_INACTIVE=1` for a cell, and aurora shows its window with `SDL_HINT_WINDOW_ACTIVATE_WHEN_SHOWN` off (releases before it ignore it).
- Volume (Windows): a cell's new game takes the Volume mixer level (its per-app volume) of the last opened game still playing, as soon as its sound starts, once per process. With no other game playing it takes the level the last one had as it closed; the first game of all keeps the one Windows gives it. The launcher reads and sets it on the game process's audio sessions on every playing output device (`multiview_window.rs` `audio`, `Multiview::match_volume`). macOS and Linux: not done (no per-app volume on macOS).
- In every playback window (not only Multiview), a click that brings the window into focus doesn't pause it; the next click does (`ReplayOverlayUI.cpp`, `UI::Hooks::window_focused`). The overlay reads the focus as it draws, but ImGui took the click in at its NewFrame, which Dolphin runs right after the previous present: the window is seen focused a frame before its click shows. So any click within 250 ms of the window first being seen in focus is the focusing one (`FOCUS_CLICK`), not only a click on the frame focus arrives.

## 4. Replays

- A game watched to its end in a cell is saved as every spectated game is: `<Replays folder>/Spectated/<date> Spectated <Mode> G<n> - <names>.brep`, listed in Replays > Spectated, with Settings > Replays > "Save Spectated Games" on (spectating.md §6.1). A game cut short (its uploader left) isn't kept; a game the cell joined part way through is complete (the watch catches up from its first frame). A set's games from before the drop aren't there.
- They play and render like any replay. Rendering stays by hand.
- They have stats and highlights (board card, 2027-01-02): each cell's game writes the fighter memory the stream leaves out, and the launcher adds it to the kept file (spectating.md §3.3). Nobody in them is the launcher's own player, so their highlights are in the Highlights page's All, not in My or Opponent Highlights, and the streaming player's clip hotkey presses make no clips.
- Until 2026-12-24 they went to `<Replays folder>/Multiview Replays/<date time> <player> vs <player>/Game <n>.brep`. Those files stay where they are, and Replays lists them in All, as their names don't say they were spectated.

## 5. Background Audio

Settings > Game > **Background Audio**, on by default, for both engines. Off: the game is silent while its window isn't in focus (Dolphin: `[DSP] BackgroundAudio`, `AudioCommon::SetFocusMuted`; recomp: `[audio] background_audio`, `AudioBackend::SetWindowFocus`, also a checkbox in its own settings). On is how both engines played before the setting. It shipped off by default at first (launcher 0.2.57), which silenced every game window that lost focus, and players asked how to get the sound back (board card, 2026-12-17); Multiview doesn't need the off default, since a cell is silent out of focus whatever the setting (§3). The default isn't saved in the settings file, so a player who never touched the toggle gets on; one who switched it off keeps off.

## 6. Build order (done)

1. Spectate: a client per cell, its playback instance, its Emissary root.
2. Emissary and Dolphin: the window file, frameless cells, raise, the overlay's buttons, Background Audio, the focus click.
3. The Multiview window: cells, drag in, replace, clear, zoom.
4. Multiview's replays.
5. Next: scoreboards, once §7 is answered; bracket drag, once tournaments are on main.

## 7. Open

- Scoreboards: over the game, or shrunken cells with a strip; and whether the caster wants ours at all.
- The caster's PC: four games plus OBS on one PC.
- Swapping two cells by dragging one onto another (§2.2).
