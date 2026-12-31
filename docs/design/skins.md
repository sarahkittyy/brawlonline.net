# Skins

The launcher's Skins tab (with a beta mark in the sidebar): a fighter's costumes shown the way the game draws them, walking on a
stage; a costume file tried in a slot before it is installed; and the Project+ HD texture pack in
one click. Branch `skins-preview` (2026-12-13, board card). Not on main and not released.

Background research (what a skin is, sources, shared skins online, import checks) is in the local
`research/09-skins.md` §10-12. This document covers what the branch builds.

## 1. Why the game renders the preview

Rendering a costume outside the game (a BRRES viewer in the launcher) has been tried, and it
broke in ways players notice: props a fighter's moveset attaches (swords, guns, Olimar's
Pikmin) were missing, and fighters drawn by special effects looked wrong. Game & Watch is the
clearest case: he is flat black with an outline because of the game's own code and his costume's
animations, not his model. A previewer that is not the game will keep finding these.

So the preview *is* the game: the render Dolphin (docs/design/highlights.md §5) plays a match the
launcher makes up, and the page shows its picture live (§3.5). Every effect, prop, shader and
costume rule is the game's. A pick swaps the fighter in that match, the way P+'s debug "On the
Fly Character Switcher" does, in about 0.6 s.

## 2. Costume files (Project+)

A costume is `pf/fighter/<folder>/Fit<Name><NN>.pac`. Which file each CSS slot loads is in
Masquerade's list `pf/info/costumeslots/<id>.masq`: 102 bytes of (team colour, file number) pairs,
the first slot first, ending at the pair whose colour byte is 0x0C. `<id>` is Masquerade's
cosmetic id in decimal (Mario 00 ... Game & Watch 18, Ganondorf 20, Mewtwo 40, Roy 41, Knuckles
42; the card's `_IDs and Info.txt`), not gmCharacterKind. File numbers are decimal in the name
(0x0F is `FitMario15.pac`). Game & Watch has one model per range of numbers (00-19 file 00,
20-29 file 01, 30-39 file 02, 40 and up file 03; P+'s `LoadFlags.asm`). The launcher's
`ppo-skins` crate (`launcher/src-tauri/crates/skins/src/costume_slots.rs`) has the table for P+'s 42
fighters; the page's list of them is `launcher/src/skins/kinds.ts`.

The CSS slot index is what SESSION and the replay carry as the costume.

## 3. The preview

### 3.1 The replay (`crates/skins/src/preview_replay.rs`)

A .brep (format 1.0) with INFO, a SETP whose SESSION is built from scratch, and FRMS chunks:

- Three ports in a time match (99 minutes, team attack on), on Smashville. Port 1 is the
  previewed fighter and costume. Ports 2 and 3 are Mario (a match of three Peaches hangs at its
  first frame; with two Marios she plays), and their pads carry the gone
  marker ("GON" at +0x39) from the first frame, so the plugin takes them out as it does a player
  who left. Gone ports only exist in 3-4 player matches, hence three. A time match goes on with
  one fighter left; a stock match would end.
- Port 1 starts at the right edge of Smashville facing the middle. Its pads in the file are
  neutral: Dolphin walks it (§3.5). Walking goes off edges in Brawl. On Battlefield the fighter
  starts on a side platform and walked off, so the walk only goes towards the middle and back.
- 400 frames; the live view goes on from frame 155 (`PREVIEW_LOOP_FROM`) past the last. GO! is
  gone by 155.
- Checksums are zero; there is no sync block, task order or init block.

### 3.2 Dolphin's preview mode

The comm file's `"preview": true` (any mode but mirror; `Dolphin/Source/Core/Core/Rollback/
ReplayPlayback.h`) arms the playback with `Session::ArmPlayback(..., preview = true)`:

- The game's own state plays. The barrier applies no recorded sync block, the setup key is not
  compared, task order is not synced, the init block is the local one (no MergeInitBlock), and
  legacy team costumes and the recorded code menu are not applied.
- Checksums are never compared, and the replay's sim version is taken as this one's
  (`play_anyway`).
- SESSION still goes through `PlaybackSession`, which checks every byte it takes, so a made-up
  file can't put more into the game than a recorded one.

### 3.3 Skins that are not on the card: the SD card overlay

A costume file being tried must reach the game as the card's own file, without writing the card:
the card may be open in the Play Dolphin, and a preview must never damage it.

`-C Dolphin.Core.WiiSDCardOverlay=<file>` opens the card read-only through
`SDCardOverlayStorage` (`IOS/SDIO/SDCardStorage.h`), which reads the card and puts the overlay's
byte ranges over it. Writes go to memory and are thrown away. File format, little-endian:
"BOSDOVL1", u32 range count, u32 0, then per range u64 offset, u32 length, u32 0 and the bytes.
Ranges are sorted, apart and inside the card; at most 256 MB and 1M ranges, otherwise the overlay
is refused and the card is read as it is. Two later versions of the format:

- "BOSDOVL2" (skins-library.md §8): the second word is a count of host files, whose names (u16 length,
  UTF-8) follow the head. A range's last word is the file its bytes come from (then a u64 offset in it), or
  0xFFFFFFFF for bytes of its own.
- "BOSDOVL3" (skins-library.md §7.1): a card larger than its image. A u64 card size follows the two words; file
  0xFFFFFFFE is a range of zeros, with nothing after it. Past the image's end the card reads as zeros. An
  engine from before 2026-12-23 refuses it, and the card is read as it is, without the skins.

The launcher writes overlays with its FAT32 writer on a handle whose writes stay in memory
(`crates/skins/src/card_overlay.rs`: `Fat32Volume::open_io` over an `OverlayIo`, ppo-brawl-assets'
`VolumeIo` trait whose writes stay in memory by sector): `write_file` the costume at the
slot's path, flush, and the written sectors (file clusters, directory entry, both FATs, FSInfo)
are the overlay. A 430 KB costume makes a 436 KB overlay in about 0.1 s.

### 3.4 The launcher side

The launcher side is Rust (the crate `ppo-skins`, set up in `app/src/install_modules.rs`); the page
calls it through `window.launcher.skins` (`launcher/src/skins/api.ts`, `ipc.ts`, `types.ts`). What it
needs of the Dolphin manager is its `SkinsDolphin` trait, implemented in
`crates/dolphin/src/for_others.rs`.

- `SkinPreviewService` (`crates/skins/src/preview_service.rs`) starts one preview match when the
  tab shows its first pick: it writes the replay (`<userData>/skins/previews/live.brep`), and an
  overlay when a file is tried, then asks the render Dolphin for it (`mode: "normal"`,
  `preview: true`, `previewLoop`, `previewView` 854x480 at 60 a second, `previewFighter`) and
  waits for the match to play and the status' `viewPort`. The page gets
  `http://127.0.0.1:<port>/<commandId>`.
- Each later pick writes the same request again with another `previewFighter` (Dolphin reads the
  comm file every 40 ms while a live view runs). Its `costume` is the costume's number, the slot's
  entry in the fighter's Masquerade list (the game loads `Fit<Name><number>.pac`; a slot past the
  first few is not its number, and a number with no file left the game waiting on it for good); a
  slot past the list is refused. A match whose frame has not moved for 5 s at a pick is started
  again. A pick that waited while a newer one came answers "superseded" and the page drops it. Another file tried, or none after one, starts the match
  again with its overlay (about the boot's time). `skins_stopPreview` (the tab closed) closes the
  Dolphin.
- It is the render Dolphin (one User folder, `DolphinManager::launch_skin_preview_dolphin`), so a
  preview is refused while a render (Replays' videos) runs, and a render asked for while the tab is
  open takes the Dolphin over (the page's picture ends; the next pick starts the match again). A
  preview's Dolphin starts unthrottled as a render does (`EmulationSpeed=0`) and goes to the
  game's own speed at its first shown frame (§3.5), silent, without the input display. One started with another overlay, or none, starts again (the
  overlay's key is in its render settings, `render_text`). The overlay
  (`ppo_dolphin_base::netplay_args::CardOverlay`: a key and a writer) is written in
  `start_playback_instance` after the card is prepared, against the card as that Dolphin boots it.
- The Skins tab (`launcher/src/renderer/pages/skins/`) has a fighter grid (stock icons), the live
  picture (an `<img>`), the CSS slots as numbered buttons, a "try a costume file" button (.pac),
  and the HD textures row. The picture is zoomed 1.5x on the fighter so the HUD (three damage
  panels, the bottom sixth of the picture) is left out.
- The first pick waits for the Dolphin's boot, the match's load and its first frames, all run as
  fast as the PC can (about 5 s); every pick after it shows in about 0.6 s (the fighter's files
  read from the card), nothing kept on disk.

### 3.5 The live view (Dolphin)

- **The match never ends** (`"previewLoop"`, `Session::ArmPlayback`'s `preview_loop`): past the
  file's last frame its inputs go on from that frame index (`PadIndex`), the end check is skipped,
  and no keyframes are taken (the match is never sought, and it plays for as long as it is
  watched). The timer is 99 minutes.
- **Nothing is shown before the loop's first frame** (`PreviewLoopTop`, `Session::PreviewShown`): the
  frames up to it run unseen, as a seek's fast-forward does, but for the last 30
  (`PREVIEW_DRAWN_BEFORE`), which run at the game's own speed: after unseen frames, and after
  unthrottled ones (late frames are skipped on their way to the screen), the stage and the
  fighters are black for some 16 frames (the HUD alone). The boot, the load and the countdown before them run unthrottled (the
  launcher starts the Dolphin at `EmulationSpeed=0`). At that frame GO! is gone, the camera is in
  on the fighter and the walk has started (the core set `EmulationSpeed` to 1 those 30 frames
  before), and ReplayPlayback starts the picture (so `viewPort` appears in the status only then, and the
  launcher's first answer waits for it).
- **Dolphin walks the fighter** (`PreviewWalk`, core `GameplaySession.cpp`): P1's stick is steered
  by where the fighter stands (`ReadFighterFields`): once it stands (status 0) for 20 frames that
  is home; it stands 40 frames, walks left (stick -0x50, ramped in by 0x10 a frame) until 60 units
  from home, stands 30, walks back until home, stands 25, then a light tap left (-0x30, 3 frames)
  turns it around. A tape played over and over drifted a few units each time (the turn on the way
  back costs some) and walked off the stage within a minute.
- **A pick** (`"previewFighter"`, `Session::SetPreviewFighter`): at the next loop top Dolphin writes
  the kind and costume into the match's setup (gmGlobalModeMelee's player `port`: `+0x00` kind,
  `+0x05` costume, `+0x06` cleared; P+'s debug switcher, `Project+/Source/Project+/Debug/
  modifiedDebug.asm`, writes the same bytes and nothing else). The game itself takes the fighter
  out and puts the new one in where the match started it: about 25-35 frames, standing or
  mid-walk. A pick made before GO! waits for it. The walk starts again from Settle.
- **A swap is a cut** (`PreviewSwapStart`): with no fighter for those frames the camera pulls back
  to the stage and comes in again on the new one at the start spot, a jump. So at a pick the
  picture is held (`LiveView::SetHeld`) and the match runs unthrottled until the new fighter has
  stood `PREVIEW_SWAP_SETTLE` (20) frames past Settle, then `PREVIEW_DRAWN_BEFORE` (30) at the
  game's speed, and the picture goes on: about 100 frames, the picture back 0.7 s after the pick
  (Fox, Peach in the harness). A pick during a swap starts it again.
- **The picture** (`"previewView"`, `VideoCommon/LiveView.h`): served on a free port of
  127.0.0.1 as `multipart/x-mixed-replace` JPEG frames (an `<img>`'s motion JPEG), any path, at
  most 4 watchers. The frame dumper reads frames back at the view's size (`LiveView::FitSize`,
  the picture's aspect in 854x480), every frame the game shows at 60 a second (fewer `fps`: one
  every 1/fps) and only while someone watches (`LiveView::Watched` keeps the frame dumper
  running; it shut down between frames otherwise). JPEG quality 80 by tinygltf's
  `stb_image_write` (already in VideoCommon), about 5 ms a frame on its own thread. The encoder
  takes each frame from a slot of its own, so the next one comes in while it encodes (one slot,
  filled only while it was idle, let every other frame through: 30 a second); a frame still in
  the slot when another comes is replaced: the game never waits for the view. About 74 KB a
  frame, 4.4 MB/s. Dolphin's VIDEO log has the rate and the cost every 10 s. The status has
  `"viewPort"` once the picture runs.

## 4. HD textures

`crates/skins/src/hd_textures.rs`. Two games have HD textures of their own: Project+ and Cobalt X. On the page each is a
small button beside the game (Cobalt X's only when the game is installed) until it is installed, then a pack in the
list. They download, turn on and go independently.

**Project+.** The P+ team's pack is a release asset of
`Project-Plus-Development-Team/Project-Plus-Dolphin` (v3.2.1b; v3.2.0 and v3.2.1 have the same
270,342,223-byte archive). It holds 4,756 .dds files (602 MB unpacked) under
`Project+ v3.2 HD Textures For Dolphin/Load/Textures/RSBE01/`.

- Install reads only the texture entries out of the archive with Range requests
  (ppo-dolphin-install's `remote_zip`), each CRC-checked, into
  `<netplay User>/Load/Textures/RSBE01-pplus/Project+ HD`; a stopped install goes on where it was. The
  archive's size and the SHA-256 of its file list (sorted "name, CRC, size" lines) are pinned, so
  a changed upload is refused. Names leaving the folder are refused. Then the netplay Dolphin's
  custom textures are turned on (GFX.ini `[Settings] HiresTextures`), and replays and renders use
  the pack too (playback_textures). Measured: 39 s on this connection.
- Before it downloads, the free disk space is checked against what the pack takes (602,603,376 bytes).
- On/off and Remove work as for any texture pack (§4.1); Remove deletes only the pack's folder.

**Cobalt X.** Its makers' own texture folder, made into a pack by `tools/games/texture_pack.py` and kept in our games
store as `textures/cobalt-x-hd-1.zip` (beside `catalog.json`, so staging has its own; pp-cdn-sync puts it on the CDN).
8,166 textures, 1,267,643,356 bytes, 1,615,839,596 unpacked, into `Load/Textures/RSBE01-cobalt-x/Cobalt X HD`. It
installs as Project+'s does.

- The folder it is made of was also a workplace (fighter files, Blender scenes, archives, an installer): the tool takes
  only what Dolphin shows, and of several textures with one name the one Dolphin finds first.
- It drops the text in the PNGs, which had file paths of their makers' PCs, and makes a texture over 4096 pixels
  smaller (one was 8976 x 5024).
- Textures lie under the first two of their folders. Deeper ones went past Windows' 260 characters, and the install failed.
- A newer pack: run the tool, put the zip in the store under the next number, and change `COBALT_HD_PACK` to what the
  tool prints. The old file stays for older launchers. The zip has to be in the store before the launcher is out.

### 4.1 The player's own texture packs

`crates/skins/src/texture_packs.rs`; on the page, `pages/skins/texture_packs.tsx`.

- A pack is a folder of a build's texture folder: `<netplay User>/Load/Textures/RSBE01-<build>/<name>`
  (skins-library.md §7.3). It comes in with the page's one import (skins-library.md §4.4), from a
  folder, a zip, a RAR or a 7z: every `.dds` and `.png`
  with a Dolphin texture name is copied, with its folders kept. A zip is read from the file; a RAR or 7z is
  unpacked in memory, up to 512 MB.
- **Costumes become skins.** The fighters' costumes a pack for Project+ repaints are made skins of their own,
  turned on, and the page opens them in Downloaded; what else it has stays a pack (skins-library.md §7.4).
- **On and off.** Dolphin has one setting for all textures (`HiresTextures`). Each pack has a
  switch of its own: a pack that is off is moved to `<netplay User>/Load/TexturesOff/<the same>`, where
  nothing reads it. Both are on one disk, so it is a rename. Turning a pack on turns the setting on;
  when the setting was off, the packs beside it are moved off first, so only the asked one comes on.
- **Removing.** The launcher deletes only packs it made (`brawlonline-pack.json` in the folder).
  What a player put in `Load/Textures/RSBE01` by hand is listed as one pack for every Brawl build, with a
  switch and Open folder.
- These are the netplay Dolphin's own folders, in the launcher's data. A Dolphin the player installed
  apart from the launcher is not touched.

### 4.2 EmissaryRecomp

The recomp reads the same files; nothing is copied. The launcher gives it, only while custom textures
are on (`emissary_launch.rs share_textures`):

- `BRAWL_TEXTURE_FOLDERS`: a file (`<userData>/skins/cards/textures.txt`) of lines `<card>\t<folder>`.
  A line without a card is for every game.
- `BRAWL_TEXTURE_CARD`: the card it starts with.

It indexes every folder at the start and shows those of the game that runs, so a switch to another game
in place changes the textures too: the static textures it kept are let go at the switch. What a player
has in the recomp's own `UserData/texture_replacements` comes first, as before. A recomp older than
this ignores both, and shows no packs.

## 5. What this branch does not do yet

- The live preview of other mods. A skin in another Brawl build's costume plays in the game
  (skins-library.md §7.2), but it is previewed in Project+.
- CSS portraits and stock icons of a tried skin in the live preview, adding costumes past a fighter's list, skins
  online (both players fetching a skin), and import checks.
- The Dolphin changes need a Dolphin release before the launcher's previews work for players; the
  current bundled Dolphin refuses a preview replay ("the replay's match setup is damaged").

## 6. Tests

- `harness/tests/test_recomp_textures.py`: a texture of a pack is drawn by EmissaryRecomp in the game the
  pack is for; after a switch to Cobalt in place, Cobalt's pack shows and Project+'s doesn't (needs
  `PPHARNESS_SG_COBALT` and `PPHARNESS_SG_COBALT_BOOT`).
- `cargo run -p ppo-skins --example try_mods`: the HD pack, a pack of one's own, and mods, without the
  launcher; `import <netplay User> <user data> <file or folder>...` does what the page's import does.
- `harness/tests/test_skin_preview.py`: a preview replay with a walking tape (preview mode without
  the loop) walks left and back to where it started with the other two fighters taken out; the
  plugin taken off the card and given back only through an overlay plays the preview (Dolphin
  read the overlay).
- `harness/tests/test_skin_live.py`: the live view: JPEG frames that change, the match playing
  past the file's last frame, Mario swapped to Fox (costume 2) then Peach (each in about 0.6 s),
  and the walk away and back over and over without drifting.
- `cargo test -p ppo-skins`: the replay's chunks and SESSION, costume paths, the overlay
  (applied to the card, the FAT reads the new file and checks clean, the card is unchanged), the
  service (one match, picks in it, a tried file's restart, superseded picks, refusals, stop), the
  HD pack's file filter and list hash.
