# Game switch: training while a search of several games runs

_2026-12-08, prototype. A launcher search of several games (every-game.md §6) waits in the launcher, so the player
loses Online Training while it runs: the game a match is found in is not known until then, and a Dolphin running
another build refuses the hand-off ("Close Project+ first"). This prototype answers whether one Dolphin can become
another Brawl build fast enough (under half a second) to train in one game and play the match in another._

## 1. The idea

Every Brawl build we play online (Project+, Cobalt, REX, vBrawl...) is the same disc, RSBE01, with another SD card
and for some another launcher `.dol`. Once a build runs, its launcher, codes, plugin and loaded files are all in the
machine's memory. So a state saved at a build's character select, loaded into a Dolphin running Project+ with that
build's card put in the slot, *is* that build: no boot, no new window, no second process.

Flow this would give (not built, §4):

1. A search of several games starts. The player trains in a "home" game (the one open, else Project+) in its Online
   Training room, as with a search of one game.
2. In the background, a hidden Dolphin (no video, muted, no controller) boots each other game of the search to its
   character select and saves a state there ("snapshot"). A snapshot is kept until Dolphin, the build or the player's
   save or settings change.
3. Found in the home game: the hand-off as today. Found in another: the open Dolphin switches to it from its snapshot
   (with a fade) and goes to that mode's character select.

## 2. What was measured

All on Sarah's PC, harness DolphinNoGUI built from main with the prototype (`dolphin/build/gameswitch`), Project+
3.2 from the harness template, Cobalt X 1.34 (the staging shared copy's card and `Cobalt Launcher.dol`).

| What | Result |
|---|---|
| Boot, disc running to the character select (P+, offline codes, boot fast-forward) | 0.9-1.7 s |
| Plain savestate load at the CSS (52 MB state, Dolphin's `load_state`) | 85-150 ms |
| `switch_game` P+ -> Cobalt and back, state read from the file | 104-121 ms (read 40-51, undo 25-48, load 25-33) |
| `switch_game` with the state prepared in memory | 48-82 ms (one first switch 118-147) |
| Plugin found again and the new build's key named, after a switch | 21-32 ms |
| Snapshot maker: hidden Dolphin, Cobalt with our plugin, launch to state saved | 19.7 s at full speed, 5.9 s unthrottled (the online codes wait on the ONLINE page for ~12 s) |
| A state made with Null video and dual core, switched into a D3D11 Dolphin | loads, plays a match (121 ms) |

**It is the same machine.** The same input tape (two tokens placed, START, a stage, ~5 s of a match) run from the same
Cobalt state in a Dolphin that booted Cobalt and in a Project+ Dolphin that switched to Cobalt: compared per 4 KiB
chunk of MEM1 and MEM2 after each step, single core. Without the plugin the two differ only in one or two chunks
(0x804de000, 0x805b4000) that differ the same way between two runs on the same machine. With the plugin (online
codes), runs differ in ~90-150 chunks between any two runs (Dolphin's host-side writes), and the switched runs have
no chunk of their own (`harness/tools/game_switch.py`: PASS). Dual core is not usable for this comparison: two runs on
one machine already differ in ~120 chunks.

**Why a switch needs more than a state load.** Dolphin keeps what it knows of the running build outside the machine:
the build's key for mm (`GameBuild`: boot file, card folder, codeset hashes, resolved once per boot), GameBridge's
plugin block (P+ and Cobalt put it at the same address, 0x9371ad40, so the block never looks "gone"), and the card's
Special Versus assets (built once per process). After a plain `load_state` of Cobalt, Dolphin still named Project+'s
key, so mm would have been told the wrong game. `switch_game` forgets all three after the load, as a boot does; Rooms
already connects again when the key changes (Rooms.cpp, "the game is now ...").

## 3. What the prototype is

- `Online/GameSwitch.{h,cpp}` (Dolphin): `Prepare(state)` reads and decompresses a state into memory (checked as a
  load checks it: this game, this Dolphin's state version); `Switch(card, state, boot)` refuses during netplay, a
  whole-machine session or a gameplay session, puts the card in (the current-run config layer, over the launcher's
  `-C`; the SD slot opens it as the state loads), keeps the running machine in memory, loads the state, and forgets
  the old build (`GameBuild::OnBoot`, `GameBridge::OnGameSwitched`, `SpecialAssets::Reset`). A state that does not
  load puts the card and the machine back.
- `State::ReadFile` (the file read of `LoadAs`, exposed for Prepare).
- Harness: `game_switch_prepare`, `switch_game`; `game_bridge_status` names the `build`.
- `harness/tools/game_switch.py`: the check above, for any mod card + boot file.

Nothing calls it outside the harness: the launcher, the plugin and the Qt Dolphin are unchanged.

## 4. What it would take to ship

1. **Plugin:** the Online Training room for a launcher search (the room and banner shown while the launcher's search
   runs, hold START to cancel it), and leaving it for the matched mode's character select.
2. **Launcher:** start the search with the open game as the home game; run the snapshot maker for the other games
   (DolphinNoGUI, Null video, unthrottled, low priority, the same User folder settings that go into a state), keep the
   snapshots per game release + Dolphin version + save/settings fingerprint; on `search-found` in another game, send
   the switch in the hand-off (`join-room.json` `kind: "queue"` with the card, snapshot and boot file), or fall back to
   today's behaviour when there is no snapshot.
3. **Dolphin:** take the switch from the hand-off file (not only the harness); a fade around it; the window title and
   Discord activity follow the new build; the switch also for the recomp (EmissaryRecomp keeps the whole game in its
   own memory; not looked at).
4. **mm/accounts:** pair a search in the player's home game first when both players' lists share it, so most matches
   need no switch.

## 5. Open questions and risks

- **Saves and settings in a snapshot:** a snapshot holds the save the build read at its boot (rules, names, unlocks).
  It must be made again when the NAND save or the player's settings change, or the switched game plays old ones.
- **Mods with a different NAND** (a build's own save store, Other Games): not this path; the online Dolphin's builds
  share the netplay User folder's NAND. The switch does not change the NAND root.
- **Builds with Dolphin-side codes** (SD-only mods' CardCodes) are not online plugin games today; they would need the
  code list switched too.
- **Settings that are part of a state** (MMU, CPU core) must be the same in the maker and the player's Dolphin.
- The undo path (a payload that fails mid-load) was not hit by the test; a file that is not a state is refused before
  anything changes.
- Not tried: the Qt Dolphin.exe, macOS and Linux, REX and vBrawl (own launchers), a switch from inside the Online
  Training room, two players switching and then playing each other online.
