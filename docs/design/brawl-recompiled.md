# EmissaryRecomp as a second game engine (design)

Status: design 2026-11-10, decisions 2026-11-12; the launcher part was built on branch `emissary-recomp` (§11), merged into main 2026-11-25 (439552bb4); new work is committed to main (card 810). The goal (2026-11-10): play P+ in the recomp from the launcher with a clean flow: a choice between Dolphin and the recomp in place of Play Button Action; download, set-up, size shown, delete and auto-update as Project Punch has; handling for a player without the Brawl disc; and every online flow (opening automatically, rooms, joining and leaving, switching queues, Direct invites, the in-game plugin).

The decisions (2026-11-12): kalomaze/EmissaryRecomp is the repo and the launcher downloads its CI's releases (nothing is compiled on players' PCs); Windows and Linux are tested first; the recomp is allowed everywhere; the work lives on a separate branch kept up to date with main until it is tested by hand; the names EmissaryRecomp, Add-ons and "Play Project+ with" stand.

Scope: the launcher's UX, install/update and the launcher <-> game contract. The game itself, its releases and its rollback are kalomaze's (`kalomaze/EmissaryRecomp`, a fork of JosiahG's Brawl Recompiled; the rollback client is PR #2, `rollback-support`); this design only states what the launcher needs from it. "Brawl Recompiled" below is the upstream program, EmissaryRecomp the release the launcher installs.

## 1. What Brawl Recompiled is, and where it stands (2026-11-10)

- JosiahG's static recompilation of Brawl (`josiahg2502-glitch/BrawlRecompiled`, GPLv3, on WiiCompiled): `main.dol` and the 126 RELs translated to C++, compiled into `engine_usa.dll` (~180 MB, plus a ~180 MB `engine_usa_v2.dll` for CPUs without AVX2). The game's data is read from the player's own extracted disc. Release v0.5.3: Windows and Linux zips (~200 MB each); macOS builds from source but has no release.
- P+ runs from an SD card image or folder; Gecko codes are installed by its own handler from a `.gct` + `gc.txt`. Code a mod replaces runs in a PowerPC interpreter: with P+ that is every fighter module (`REL module ft_marth ... is not the disc's: linking it in place, untranslated`) and ~1,240 code-patched functions.
- kalomaze's branch adds GekkoNet rollback over our gp-v29 region set and our gameplay checksum. Tested here on 2026-11-09 (`reference-brawl-recompiled-eval` memory): three of Sarah's room replays, 19,720 frames, matched Dolphin's recorded checksums with a 3-frame rollback every frame, after a one-line fix to the stage-start hook. As of 2026-11-10 it also plays a **Direct** match against a normal Brawl Online Dolphin (`docs/online-client.txt` there: "1,069 frames and 12 rollbacks with zero desyncs") through a Python "online companion" plus our `mmclient` crate. Ranked, rooms, teams and spectators are not implemented.
- Performance is not there yet: ~21 ms of CPU per P+ frame in WSL (interpreted fighters; `GuestCodePatch::SyncPages` ~1,700 times a frame), vs ~2.8 ms for our Dolphin. Others are on it; the launcher work below does not depend on it, but **nothing ships to players until a P+ match holds 60 fps with rollback on a mid-range PC** (§9 gates).

## 2. Answers in short

| Question | Answer |
|---|---|
| Replace "Play Button Action"? | Yes: **Settings > Game > "Play Project+ with": Dolphin / Brawl Recompiled (Beta)**. "Launch Dolphin" (open Dolphin without a game) moves to a button in Settings > Netplay Dolphin (§4.2). |
| Separate section or combined? | Combined: Settings > Training becomes **Settings > Add-ons**, with one card per add-on (Project Punch, Brawl Recompiled), the same layout and the same state machine (§4.1). |
| Download, size, delete, auto-update | As Project Punch, plus a "Keep up to date" toggle and staged updates that apply only while the game is closed (§5). |
| Central repository, CI? | `kalomaze/EmissaryRecomp`: its GitHub releases are what the launcher downloads (the latest release's `-Windows.zip` / `-Linux.tar.gz`, checked against GitHub's sha256). No fork of ours, nothing compiled on players' PCs (§7). |
| No Brawl ISO? | The recomp is not an alternative to the ISO: it plays the disc's files and needs the player's own copy, like Dolphin. With no valid ISO, its card says so and offers the same ISO picker; the files are extracted from whatever image the launcher already accepts (§6). |
| All Brawl mods in Other Games? | Not at first. Other Games rooms play whole-machine rollback (`MachineSession`), which a recomp can never match. **Brawl Recompiled plays Project+ only (Play's queues, rooms, Direct); Other Games always opens Dolphin**, automatically (§8.4). Mods on the recomp (P+Ex, REX, Minus) would be recomp-only rooms later, and they run mostly interpreted. The mods that play in P+'s own online flow (Cobalt, Project+ Ex: `docs/design/pplus-mods.md`) play in the recomp too, against Dolphin players of the same build (§29). |
| All our flows | The recomp speaks the **same launcher contract** as the netplay Dolphin: the same `User/Online` files (`user.json`, `join-room.json`, `game-status.json`, `input-delay.json`, `quit-if-idle*.json`, `mods-*.json`), the same SD card with our plugin, the same netplay save. The launcher picks the engine once, at launch; every flow after that is unchanged (§8). Each recomp release declares which modes it can play, so it ships before parity, with Dolphin taking the rest (§8.3). |

## 3. Principles

1. **One engine choice, made at launch.** Everything after a launch (room clicks, invites, queue switches) goes to whichever client is running, through the files it already uses. No mid-session engine switches.
2. **Same contract, not a second launcher path.** The recomp side (companion or in-process) implements the existing `User/Online` file contract and the plugin's PPOM block. The launcher gets a `GameClient` abstraction with two implementations; the flows don't know which one runs.
3. **Never block play.** When the recomp can't take a request (not installed, updating, out of date, mode not supported), Dolphin plays it, and the player is told why in one line. The only prompt is when a running recomp has to close.
4. **Beta behind a flag first.** `ENABLE_RECOMP` (launcher flags) hides all of it until the gates in §9 pass.
5. **Mirror Project Punch.** Same component, same IPC shape (`getState / install / cancel / remove / onState`), same download-continues-with-popup-closed behavior.

## 4. UX

### 4.1 Settings > Add-ons (was Training)

Two cards, the same component (`AddonCard`), one per add-on.

```
ADD-ONS

┌ Project Punch ─────────────────────────────── v1.3.1 · Installed ┐
│ Training mode tools by WispSSBM (lab in Training).               │
│ SD card: …/project-punch/sd.raw  (2.1 GB)        [Open] [Remove] │
└──────────────────────────────────────────────────────────────────┘

┌ Brawl Recompiled  BETA ───────────────────────── v0.6.0 · Ready ┐
│ Brawl as a native PC program instead of Dolphin.                 │
│ Plays Project+ online with Dolphin players. Other Games and        │
│ replays still use Dolphin.                                        │
│                                                                   │
│ Program 248 MB · Game files 6.8 GB (from your disc image)         │
│ [x] Keep up to date automatically                                 │
│ [Play with it ▸ Settings > Game]   [Open folder]   [Remove]       │
└──────────────────────────────────────────────────────────────────┘
```

What the Brawl Recompiled card shows per state (§5): `Not installed` → **Download (101 MB download, 7.1 GB on disk)**; downloading `43 / 101 MB` with Cancel; `Preparing game files 1,204 / 3,869` with Cancel; `Update available: v0.6.1 (101 MB)` → **Update**; `Update ready, applies when the game closes`; `Needs your Brawl disc` → **Choose disc image**; `Not available on this computer` (an Intel Mac: the macOS build is Apple silicon only; a CPU without SSE4.2) with no buttons; errors with **Retry**.

The download figure is the real one for this PC: the AVX2 or the v2 engine only, not both (§7.3).

### 4.2 Settings > Game: "Play Project+ with"

Replaces "Play Button Action":

```
Play Project+ with
  (•) Dolphin
  ( ) Brawl Recompiled  BETA      Not installed · Set up
```

- Picking Brawl Recompiled when it is not installed opens its Add-ons card with Download focused (and keeps the choice: when the install finishes, it is selected).
- The status beside it is the card's one-line state: `Ready`, `Updating 43%`, `Needs your Brawl disc`, `Update required` (red).
- Disabled while a game is running ("Close the game to change"), as the ISO setting is.
- The old "Launch Dolphin" choice becomes **Open Dolphin** in Settings > Netplay Dolphin (beside Configure). Existing `launchGameOnPlay = false` users are migrated to "Dolphin" with that button shown once in a toast.

### 4.3 Home

- The Play button stays one button. With the recomp chosen and ready, a small `RECOMP` tag sits under its label; tooltip "Plays with Brawl Recompiled (beta). Change in Settings > Game".
- When a launch falls back to Dolphin (§8.3), a toast: "Brawl Recompiled can't play Ranked yet: playing with Dolphin." Once per mode per launcher run.
- The update badge: while a required update downloads, Play shows the progress as it does for P+ setup (`Updating Brawl Recompiled 43%`), then launches.

### 4.4 In game

- Controllers are set in the game (F10 / Home on a controller), the recomp's own menu. The launcher's Controls entry for the recomp opens nothing extra in v1; it explains "Set up controllers in game with F10".
- GameCube adapter: the recomp must read the adapter's raw values as Dolphin does (today SDL rescales them and a fixed deadzone of 8000/32767 zeroes small tilts). This is a fork change (§7.5), required before beta: the same player must feel the same stick on both engines.

## 5. Add-on state machine (Brawl Recompiled)

State is computed in the launcher (like Project Punch's, `project_punch.rs`) and pushed to the page with `ipc_recompState`.

| State | Card shows | Events → next state |
|---|---|---|
| `Unavailable` | "Not available on this computer" (an Intel Mac; CPU without SSE4.2) | none (terminal) |
| `NeedsDisc` | "Needs your Brawl disc" + **Choose disc image** | valid ISO set → `NotInstalled` (no program) or `PreparingFiles` (program installed, files missing/other disc) |
| `NotInstalled` | **Download** (`101 MB download, 7.1 GB on disk`) | Download → `Downloading`; ISO cleared/invalid → `NeedsDisc` |
| `Downloading` | `43 / 101 MB`, Cancel | verified → `PreparingFiles` (or `Ready` if the game files are current); Cancel → previous state, partial file deleted; error → previous state + `error` |
| `PreparingFiles` | `Preparing game files 1,204 / 3,869`, Cancel | done → `Ready`; Cancel → `NotInstalled`-with-program (shows **Prepare game files**); not enough space → same + `error` |
| `Ready` | version, sizes, auto-update toggle, Open folder, Remove | launch → `Running`; newer release seen → `UpdateAvailable`; Remove → `Removing`; ISO with other game data → `PreparingFiles` on next Play; ISO cleared → `NeedsDisc` |
| `Running` | "Open" (Remove and Update disabled: "Close the game first") | exit → `Ready` (or `Staged` → applied → `Ready`) |
| `UpdateAvailable` | `Update available: v0.6.1 (101 MB)` + **Update** | auto-update on, or Update → `Downloading` (into `versions/<new>`) → `Staged` |
| `Staged` | "Update ready, applies when the game closes" | no recomp running → switch `current.json` → `Ready` (old version deleted) |
| `Removing` | spinner | done → `NotInstalled` |

Plus two flags on top of `Ready`:

- `required`: the installed release's `protocol` differs from the launcher's `RECOMP_PROTOCOL` (§7.4). Play with the recomp first downloads the update (progress on Play), then launches. Never plays a mismatched pair.
- `error`: the last job's error, with the phase; Retry restarts that phase only.

Rules:

- **Downloading** survives the popup and the page closing (as Project Punch); the job is in main. Cancel deletes the partial file; nothing half-installed stays.
- **PreparingFiles** extracts the game files from the Settings ISO with the bundled `DolphinTool extract` (every format the launcher accepts, §6). It's a separate phase so a new disc (or a removed one) only redoes this part. It checks free space first (`needs 6.8 GB on <drive>, 2.1 GB free`).
- **Auto-update** (default on): checked at launcher start and every 6 h. A newer release downloads in the background into `versions/<ver>/`; when it's verified it is **Staged**, and the switch (one `current.json` write) happens when no recomp is running. With the toggle off, the card shows **Update** and the update happens only when `required`.
- **Remove** (game closed): deletes the program, the extracted game files and its user data except the saves folder (kept in the Add-ons folder, mentioned in the confirm: "Your Brawl Recompiled settings are deleted. Replays stay.").
- `Running` comes from the client manager (§8.1); Remove and Staged→Ready wait for it.

On disk (`<netplay>/brawl-recompiled/`, in `PROTECTED_ENTRIES` (`dolphin_install/src/bundled_dolphin.rs`) like `project-punch` so it survives launcher updates and moves with the game files):

```
brawl-recompiled/
  current.json            {version, engine: "avx2"|"v2", installedAt, discGameData}
  versions/0.6.0/         the release (engine_usa.dll or _v2, loader exe, DLLs)
  game/DATA/              the extracted disc (sys/, files/)
  user/                   the recomp's UserData: Config.toml, Logs, Cache (no NAND, no SD: §8.2)
```

## 6. The disc

- The launcher already has the player's ISO (Settings > Game), verified by game data (`docs/design/disc-images.md`): NTSC-U Rev 1 or Rev 2, ISO / RVZ / WBFS / scrubbed. The recomp needs the files extracted: `DolphinTool extract -i <iso> -o <brawl-recompiled>/game` (we ship DolphinTool). Rev 1 and Rev 2 have the same game files and their `main.dol` differs in one word; the recomp runs its own translated `main.dol`, so **both revisions work**. Until recomp eefe53f the recomp's game folder check took Rev 1 only and turned the launcher's Rev 2 extraction away ("That is Super Smash Bros. Brawl revision 2. This port runs only revision 0"). Now it takes 1 or 2, and `dvd.cpp` hands a Rev 2 disc's ID to the game as Rev 1's: the translated `main.dol` is Rev 1's, whose revision check compares with 1, so guest RAM is then the same as on a Rev 1 disc. Rev 2's extracted partition has the same 5,325 files; only `sys/boot.bin` and `sys/main.dol` differ, by the revision byte each.
- `current.json.discGameData` remembers which disc the files came from. A changed ISO setting with the same `game_data` changes nothing; a different one re-runs PreparingFiles.
- **No ISO, or an invalid one:** state `NeedsDisc`. The card says "Brawl Recompiled plays the files of your own Brawl disc. Choose your disc image in Settings > Game first." with a **Choose disc image** button (the same picker). The quick start never asks about the recomp.
- The image read in place (recomp PR #19, AlephZeroChill, merged into windows-build 2026-11-30): the runtime reads ISO, CISO, WBFS, GCZ, WIA and RVZ (zstd) images directly (Wii partition decryption per 0x8000 cluster; WIA/RVZ via Dolphin's reader), byte for byte as the extraction. A release that has it holds `--probe-disc` (feature `discImages`); the launcher asks `WiiCompiled --probe-disc <Settings disc>` and, at exit code 0, writes `game.json` with `image: true`, gives the recomp the image as `dvd_root` (`gameRoot()`, Play and replays) and extracts nothing. An extraction made before (`game/`, 7.2 GB) is removed at the next Play or by the launcher's 30-minute / 6-hour tick (`useImageForGame`), never while the game or a replay plays from it. Images the program refuses (NKit, WIA/RVZ with LZMA or bzip2) and releases before it are extracted as before; a refused image isn't asked about again while the launcher runs. Read timing (card 1036): no measurable change per frame or per rollback; an image on a slow hard drive can hitch in the first seconds of the first match while the read cache fills (up to 1 GiB; less, or none, on a PC short of memory: section 43).

## 7. EmissaryRecomp's releases

### 7.1 Where they come from

`https://api.github.com/repos/kalomaze/EmissaryRecomp/releases/latest`, as Project Punch's (`PPO_EMISSARY_TAG` installs another tag, to test updates). v0.6.0 (2026-11-12) has `BrawlRecompiled-v0.6.0-Windows.zip` (208 MB: the upstream launcher, `engine/brawl-engine.exe`, `engine_usa.dll` and `engine_usa_v2.dll` for CPUs without AVX2, the loader picks one) and `BrawlRecompiled-v0.6.0-Linux.tar.gz` (118 MB; glibc 2.38+, e.g. Ubuntu 24.04), each with a sha256 digest. macOS had no release then. Since card 805 (2026-11-25) a release can carry `EmissaryRecomp-<tag>-macOS.tar.gz` (Apple silicon, built on a Mac by the recomp's `tools/release-macos.sh`), whose program is `Emissary.app/Contents/MacOS/Emissary` (the Dock and Cmd-Tab show "Emissary" and its icon); an Intel Mac stays `unavailable`.

When the API refuses (bug report #500, 2026-12-06: HTTP 403 for days, the launcher stuck on v0.7.12), the launcher reads the release without it (`releaseFromPages`): the latest tag from where `https://github.com/kalomaze/EmissaryRecomp/releases/latest` redirects (`/releases/tag/<tag>`, a HEAD without following), then the release's `manifest.json`, whose `platforms` list each download with its `size` and `sha256` (`releaseFromManifest`, the same as the API's digests). The API allows 60 calls an hour per address without a login, and carrier-grade NAT (that reporter's network check) puts many players behind one address; release pages and downloads don't count against it. A release without `platforms` in its manifest can't be read this way (every CI release since v0.7.0 has them). Project Punch reads only the API still (its releases have no manifest).

v0.6.0 has no rollback yet (that is PR #2), and no release has the live online companion (§8.2).

### 7.2 What the launcher does with one

Unpacks it into `versions/<tag>/`, without the upstream launcher (`Brawl Recompiled[.exe]`: the game's own update check only works beside it, so the launcher stays the only updater) and without `engine/portable.txt` and `engine/UserData`. The runtime looks for `portable.txt` up to 4 folders above its program, so `<emissary-recomp>/portable.txt` makes `<emissary-recomp>/UserData` its settings, saves and logs, kept across versions.

Play never starts the game from `versions/<tag>/`: before each start that folder is hard-linked into `<emissary-recomp>/program/` (relinked only when the version, its install or its engines changed, linked beside it and swapped in by renames), and the game starts from there; replays and spectating likewise from `playback/program/`. Windows keeps a program's volume in its mixer by the program's full path (`HKCU\Software\Microsoft\Internet Explorer\LowRegistry\Audio\PolicyConfig\PropertyStore`, one entry per `...\versions\v0.7.x\WiiCompiled.exe`), so a folder per version started every update at full volume again. A folder a game may still run from is never relinked (Windows renames a folder whose program runs, so a rename can't tell): Play then starts from `versions/<tag>/` that once, and a replay started while one of the version before plays runs from `playback/versions/<tag>/` that once.

### 7.3 What would help from the releases

- A small `manifest.json` asset: the protocol version (§7.4), the modes the release can play online (§8.3), and the least launcher version. Until then the launcher can only compare tags.
- One engine per download (AVX2 / v2), which halves it: done since recomp 77e041c (§26); later binary diffs between versions.

### 7.4 Compatibility

The recomp and Dolphin must simulate identically and speak the same protocol, so the launcher carries `RECOMP_PROTOCOL` (bumped whenever the plugin protocol, the gameplay region set, the setup sync or the checksum changes on the Dolphin side). A recomp whose manifest `protocol` differs is `required` (§5). mm learns the engine too: the hello, the ticket and the game report carry `engine: "dolphin" | "emissary"` and the engine's version (built 2026-11-19: brawl-online-core.md §10, "Which engine"), so desync and speed numbers can be split by engine (`pp-admin speed`), and Ranked could refuse it if its numbers were bad (it is allowed: §10, D3).

### 7.5 What the launcher needs from EmissaryRecomp

Done already (2026-11-12): the read-only SD card (`BRAWL_SD_VOLATILE_WRITES=1` in PR #2: the image is opened read-only, the game's writes stay in memory); the stage-start hook (fixed differently in PR #2); the launcher's `join-room.json` / `game-status.json` (kalomaze's companion speaks them, Direct and Unranked only). The launcher sets up the rest itself (`launcher/src-tauri/crates/emissary/src/launch.rs`): the card as `UserData/sd.raw` (a hard link), `NETPLAY.GCT` + `gc.txt` from the card as `UserData/Codes/`, the netplay save as `UserData/NAND` with the netplay Dolphin's own Brawl save linked in (below), `dvd_root` and the 16:9 mode in `Config.toml`.

On a drive without links (exFAT, bug report #1208) the launcher names the files instead, to a release that reads them (feature `cardInPlace`): `BRAWL_SD_IMAGE`, the card itself, and `BRAWL_SAVE_DIR`, the netplay Dolphin's Brawl save folder. Nothing is copied. An older release can't play there, and the error says the drive must be NTFS. Replays there play without the HD texture packs.

Still needed:

1. **The online companion as part of the release, native** (§8.2): today it is Python (`tools/online` on `rollback-dolphin-crossplay`) plus our `mmclient`, which the launcher can't ship. Until then Play with EmissaryRecomp starts the game without online play.
2. **Raw GameCube adapter input** (§4.4).
3. The modes past Direct and Unranked (§8.5): rooms, 2v2, Ranked, being spectated.
4. `.brep` recording of its games (same format), so replays, highlights, stats and Ranked reports work; playback stays on the playback Dolphin (since 2026-11-27 replays and spectating play in the recomp when Play does: brawl-online-core.md §12.1).

## 8. Flows

### 8.1 The client manager

`DolphinManager` (`launcher/src-tauri/crates/dolphin/src/manager`) today has instance kinds `netplay` and `playback`. Add `recomp` as a second **online client** kind, behind one interface:

```ts
interface OnlineClient {
  kind: "dolphin" | "recomp";
  launch(opts: LaunchOptions): Promise<void>;   // spawn; resolves when the process runs
  onlineDir: string;                             // where join-room.json / game-status.json live
  running(): boolean;
  close(): Promise<void>;
  onExit(cb): void;                              // crash logs: the recomp writes UserData/Logs/<run>/console.log
}
```

At most one online client runs. `netplayOpened` in the store becomes `onlineClient: {kind, pid} | null`; the existing "game running" guards keep working.

### 8.2 What the recomp gets at launch (same as the netplay Dolphin)

| Dolphin today | Recomp |
|---|---|
| `-u <netplay>/User`, `User/Online/user.json` (account) | the same `User/Online` folder as its online dir (the account, the handoff files) |
| `pponline-sd/sd.raw` (P+ card + `PPOnline.rel`), read-only | the same image, read-only, codes from its `NETPLAY.GCT` |
| `Project+ Netplay Launcher.dol` boot | not needed: the runtime installs the codes itself |
| `NetplaySave` copied into the Wii NAND at boot | the same template copied into `user/NAND` at each launch, its `title/00010000/52534245/data` a link (a junction on Windows) to the netplay Dolphin's own Brawl save (`<User>/Wii` or NANDRootPath), so name tags, rules and records are the same in both and what either writes the other reads next. Dolphin plays P+ online on that save too, and nothing online reads the save beyond what the session syncs (game-code.md, "Online determinism"). Without a save P+ boots with there, the template's copy plays. Removing the add-on takes the link away first; Node's recursive delete doesn't follow it either. Checked: a recomp on a save linked across drives listed its tags, wrote a new tag (autosv0/1) through the link, and a Dolphin on that save listed it |
| `-C` overrides: mm/accounts URLs, music, input delay profile, potato mode, SYSCONF | the config file (§7.5.1): URLs, music, input delay profile; potato mode maps to resolution 1x + no interpolation |
| `game-status.json` written by Dolphin | written by the recomp side, same schema |

Whether the recomp side is in-process C++ (Dolphin's `Online/` sources built into the runtime against a small host interface: guest memory, frame hooks, the rollback session) or one native companion process (kalomaze's current shape, rewritten off Python), the launcher sees the same files. **Recommendation to the engine people:** share Dolphin's `Online/` code rather than re-implement it (`dolphin/Source/Core/Core/Online/*.cpp` is ~18,000 lines: GameBridge, Rooms, Matchmaking, GameSetup, Chat, RoomMessages, Ranked, Spectate, RoomWatch, SpeedCheck...; a second implementation would drift with every feature we add).

### 8.3 Choosing the engine for a launch

```
effectiveEngine(request):
  if request is Other Games room            -> dolphin              (§8.4)
  if setting != recomp                      -> dolphin
  if recomp state not Ready                 -> dolphin + toast "Brawl Recompiled is <state>: playing with Dolphin"
  if recomp.required                        -> update first (progress on Play), then recomp; on failure dolphin + toast
  if request.mode not in manifest.modes     -> dolphin + toast "...can't play <mode> yet"
  else                                      -> recomp
```

`request.mode` is what the launch is for: `menus` (Play), `room`, `create-room`, `direct`, `queue:unranked|ranked|twos`, `watch`. Play from Home opens the menus, where the player may go anywhere; there the plugin's own menus grey out modes the running engine can't play (a `Local` flag the recomp side sets from its manifest), so a recomp in the menus never tries Ranked before it's supported.

### 8.4 When a client is already running

| Running | Request | What happens |
|---|---|---|
| none | anything | launch `effectiveEngine`, then hand the request off as today (`room_handoff.ts`: write `join-room.json`, wait for `game-status.json`) |
| recomp | P+ room / Direct / queue it supports | hand off as today |
| recomp | Other Games room, or a P+ mode it doesn't support | dialog: "This needs Dolphin. Close Brawl Recompiled and open it in Dolphin?" [Open in Dolphin] [Cancel] (refused while `busy`, as today's busy rule) |
| dolphin | anything P+ | hand off to Dolphin as today (the engine setting applies from the next launch) |
| dolphin (Other Games game) | P+ request | today's behavior (unchanged) |

### 8.5 Flow checklist (what the recomp side must do, per flow)

Each item is a row in the recomp's `modes`/features list and a test in its CI or the harness:

1. Boot straight to the menus (the plugin's title skip), `game-status.json` within the launcher's timeout. Measure cold boot (the runtime reads ~1 GB of disc files into a cache: 16 s cold here).
2. `join-room.json`: room join, create (with ruleset, public/private), Direct (`connectCode`), queue (`unranked`/`ranked`/`twos`); `lastRequest` answers; `busy` refusals.
3. Rooms: slots, ready, teams, rulesets and stock control, sit out, open slots, room watch (watching the room's game inside the game), leave, host changes, room chat.
4. Queues: Unranked, Ranked (ping check popup, match quality abort, lone reports, set flow, character-first sets), 2v2 (party, pair room), switching queues from the launcher while searching.
5. Direct invites from the launcher and from the in-game keypad.
6. Live input delay (`input-delay.json`), quit-if-idle, the pause quit/runback rules per mode, desync recovery (restart from last agreed stocks).
7. Being spectated (Ranked always streams inputs to mm; the Spectate tab's viewers use the playback Dolphin) and `.brep` recording.
8. Speed check reports with `engine` (§7.4); crash logs collected into the launcher's bug report zip.
9. Chat key, name tags over fighters, music toggle, Wii Remotes (port rules of bug #89).

## 9. Plan

| Phase | What | Who | Done when |
|---|---|---|---|
| 0 | Decisions D1-D5 (§10). | Sarah | answered |
| 1 | Fork repo, merge kalomaze's branch, CI for Windows + Linux producing the §7.3 artifacts and manifest; encrypted inputs; the private replay gate (the 3 replays from 2026-11-09 + a corpus of recent prod replays from players who consent, or Sarah's own). | us + kalomaze | a tagged release builds from CI and passes the gate |
| 2 | Fork changes §7.5 1, 2, 4, 5 (launch config, read-only card, raw adapter, pinned state). | us | the recomp boots P+ online from launcher-made config with no manual files |
| 3 | Launcher add-on: the add-on's state machine, download/verify/extract/update/remove, Settings > Add-ons card, Settings > Game choice, Home tag, migration of Play Button Action. Behind `ENABLE_RECOMP`. Storybook stories for every card state. | us | install → play menus → remove works on Win + Linux; Storybook reviewed |
| 4 | Client manager `OnlineClient`, `effectiveEngine`, the §8.4 table, the plugin's mode greying flag. | us | every row of §8.4 has a test |
| 5 | Online parity, mode by mode (Direct → Unranked → rooms → 2v2 → Ranked), each mode added to `modes` when its §8.5 items pass against a prod-version Dolphin in staging (`tools/staging/staging.py`). mm gets `engine` in tickets and reports. | engine people + us | per mode |
| 6 | Closed beta: flag on for testers; desync and speed split by engine in `pp-admin speed`. Gate to open beta: a P+ match with rollback holds 60 fps on a mid-range PC; desync rate not above Dolphin's. | Sarah decides | numbers in |
| 7 | Open beta (flag on for all, setting default Dolphin); macOS release; direct ISO reading (§6). | | |

Estimates for phases 3-4 (the launcher part): about a week of focused work; it can start before the engine is fast, against today's recomp.

## 10. Decisions for Sarah

All answered on 2026-11-12:

- D1: the launcher downloads kalomaze's releases (his CI); nothing is built on players' PCs.
- D2: Windows and Linux now; macOS later (it is being worked on upstream).
- D3: **the recomp is allowed everywhere**, Ranked included. mm still learns the engine (§7.4) so desyncs and speed can be split by engine.
- D4: "EmissaryRecomp" (with a BETA tag), "Add-ons", "Play Project+ with".
- D5: no repo ownership for now; kalomaze would hand it over if needed.

The questions as they were asked:

- **D1, distributing the engine.** The engine DLL contains Brawl's code, translated. Upstream ships it the same way (that's how v0.5.3 is distributed), but it is a different legal exposure from shipping Dolphin and a plugin. Options: (a) ship it built by our CI, as upstream does; (b) never ship it: the launcher compiles it on the player's PC from their disc (needs a ~1.5 GB toolchain download and 20-60 minutes of CPU with 16 GB of RAM, once per update); (c) download upstream's own release files and only add our pieces (not possible while the runtime and the game code are one DLL). Recommendation: (a), with the repo itself free of game code, and revisit if anyone objects.
- **D2, platforms.** Windows + Linux first (both have releases upstream), macOS (arm64) after. OK?
- **D3, Ranked.** Let recomp players into Ranked from day one of beta, or keep Ranked on Dolphin until the desync numbers by engine are in? Recommendation: keep Ranked on Dolphin until then.
- **D4, names.** "Brawl Recompiled (Beta)" in the UI, "Add-ons" for the settings section, "Play Project+ with" for the choice.
- **D5, ownership.** The fork under `sarahkittyy/`; kalomaze (and whoever else) as collaborators on it, with the online side built on shared `Online/` code (§8.2) rather than the Python companion. That is their call as much as ours; this design only needs the §8.2 contract.

## 11. Built so far (branch `emissary-recomp`)

Launcher, 2026-11-12:

- `launcher/src-tauri/crates/emissary/src/emissary.rs`: the add-on (§5): the latest release for this platform, download with progress and sha256, unpack into `versions/<tag>`, the disc's files with `DolphinTool extract -g` (progress from its `Extracting: ... | N%` lines; about 4 minutes, 6.8 GB), staged updates while the game runs, Cancel, Remove. Its tests (13 at the time).
- `launcher/src-tauri/crates/emissary/src/launch.rs`: the launch set-up of §7.5; `DolphinManager::launch_emissary` (`dolphin/src/manager/emissary_launch.rs`): Play starts it as the netplay instance when Settings > Game says so and it is ready, else Dolphin plays (logged).
- `launcher/src-tauri/crates/emissary/src/setup.rs`: IPC, the Settings disc's check, the auto-update (a minute after start, then every 6 hours; only once installed).
- Settings > Add-ons (`addons_settings/`): Project Punch's card and EmissaryRecomp's; Settings > Game: "Play Project+ with" (`play_project_plus_with_setting.tsx`), which replaced Play Button Action (whoever had Launch Dolphin gets the game on Play again; Configure Dolphin opens Dolphin without one). Stories: `lib/EmissaryRecomp`.
- `emissary-recomp` is a protected folder of the netplay install (launcher updates keep it, a game files move takes it along).

Not yet (then): the online companion (§7.5), the mode greying of §8.3, the §8.4 dialog, the Home tag and toasts (§4.3). §12 replaces the companion, the dialog and the fallback toast.

## 12. Playing with it for real (branch `emissary-launcher`, 2026-11-19)

Decided 2026-11-19: Other Games and mods stay on Dolphin, and the recomp closes for an Other Games room; the recomp is versioned, and a new release is installed when a player next plays, as long as that never cancels a Ranked set's game 2 or 3 or interrupts a game in progress. The companion is gone: the recomp runs Brawl Online's core in-process (docs/design/brawl-online-core.md §10).

**Launch** (`emissary/src/launch.rs`, `DolphinManager::launch_emissary`): `BRAWL_ONLINE_CORE=<netplay User folder>` (the core reads Config/*.ini, Online/ with the account and the hand-off files, writes Logs/dolphin.log and replays, as Dolphin with `-u`) and `BRAWL_SD_VOLATILE_WRITES=1`, plus the UserData set-up of §11. The core can't be given Dolphin's `-C` overrides, so the launcher writes them into those ini files before each start: the logging every Play gives Dolphin (`LOGGING_CONFIG_ARGS` into Logger.ini; without it the core logs nothing), and in test mode `PPO_DOLPHIN_EXTRA_ARGS` (the staging servers) into Dolphin.ini. The recomp is started with its output ignored (it keeps its own `UserData/Logs/<run>/console.log`). A release plays online when its program reads both `BRAWL_SD_VOLATILE_WRITES` and `BRAWL_ONLINE_CORE` (scanned at install; v0.6.0 and the companion's `BRAWL_ONLINE_IPC` builds do not).

**Releases** (what the launcher expects from EmissaryRecomp's CI): assets `EmissaryRecomp-<tag>-Windows.zip` / `-Linux.tar.gz` holding `WiiCompiled[.exe]` with its DLLs, `Sys/` and `wii_bootstrap/` (at the top or in one top folder; a `portable.txt` or `UserData/` in it is dropped: ours are two folders up), and `manifest.json` `{version, brawlOnline, protocol}`. `protocol` must equal the launcher's `EMISSARY_PROTOCOL` (1; bumped when what a release needs from the launcher's launch changes), else the release doesn't play (and a newer one for another protocol doesn't replace one that plays). `brawlOnline` is shown and logged; holding a recomp built from an older core to an update is mm's (the engine card). A release without a manifest plays if its program has both switches. `PPO_EMISSARY_RELEASES=<dir>` (test mode or unpackaged) serves releases from `<dir>/<tag>/` instead of GitHub.

**Updates, the way the launcher's own gate works** (`app_updater.rs`: no Dolphin starts while a newer launcher is out; a running one is left alone): Play asks for the latest release again when the last answer is older than a minute (5 s at most; offline, the installed release plays), switches to a release downloaded while the game ran, and downloads a newer one before the game starts, its progress on the Play button ("Updating"). If that download fails, Dolphin plays. While the recomp runs nothing stops it: the auto-update (every 30 minutes while Play plays with it, else 6 hours) downloads a newer release beside it (staged), and the next room, Direct or queue click closes the recomp only when its game is idle, then starts the new one with that click (`closeEmissaryForUpdate`). A set between its games is a session (`busy`), so Ranked games 2 and 3 are never cut.

**Idle** for the recomp (`emissary/src/close.rs`) is its game-status.json (written by the core in it, fresh, with its pid) saying `idle`: the menus, an idle online character select, a room between games. Dolphin answers quit-if-idle from its main window, which the recomp doesn't have; `close_netplay_if_idle` answers false at once for it, so Project+ clicks go to the running recomp. Closing asks it as its window's close button does (WM_CLOSE through `taskkill` without /F; SIGTERM elsewhere), so the core leaves its room and logs out; it is ended after 15 s.

**Other Games, Project Punch** (`closeNetplayForOtherGame`, used by the mods manager and Project Punch): an idle recomp closes and Dolphin opens the room; one in a game stays and the click is refused as with a Dolphin in a game. Project Punch then starts where Play plays (bug report #614): in the recomp on its own card, else in Dolphin with the same `emissaryFallback` warning as Play (brawl-online-core.md §12.1's table). This replaces §8.4's dialog. Quitting the launcher in its Launch Project+ mode closes the recomp too.

**Falling back to Dolphin is never silent** (§4.3): Play's result carries why (`emissaryFallback`: its state, a release that can't play online, or the update's error) and Home shows a warning toast. Play refuses a missing or invalid disc before the recomp comes into it (Dolphin couldn't play either), so the add-on's "needs your disc" only means its disc check hasn't come back yet: Play waits for that check instead of falling back. Its text reuses the card's strings (`noOnline`, `statusText`) with one new one, `usingDolphin`: "EmissaryRecomp: {why} Using Dolphin."

**Logs:** the bug report zip (and Download logs) has `emissary-recomp/Logs/<run>/` of its last 3 runs, its Config.toml, and the core's crash dumps `recomp-<pid>.dmp` from the netplay User folder's Logs (the newest 3, whole, only when they fit the report's per-file cap; they are no longer cut to their end with the netplay Dolphin's logs).

**Hangs** (bug report #382, recomp `CoreWatchHangs`, brawl_online_harness.cpp, Windows): a recomp whose window is "Not responding" for 8 s (IsHungAppWindow, checked once a second; its window's messages are handled on the game's thread) logs `hang watch: the window has not responded for 8 s (thread N, the game's); window thread stack <module>+0x<offset> < ...` to console.log and the core's dolphin.log, and, once a run, a minidump (thread stacks, thread info, handles; no heap, about 0.6 MB) to the same `recomp-<pid>.dmp`, written by a second process (`WiiCompiled --write-hang-dump <pid> <path>`, hang_dump_helper.h, handled by the loader before the engine loads). `hang watch: the window responds again, after about N s` follows one that comes back. Before it (v0.7.5 and older), a hang left nothing: closed while "Not responding", the recomp exits 0xCFFFFFFF with no crash log, and the core's session loop watch only runs in a match. Offsets resolve with the build's WiiCompiled.map, or for a release with llvm-symbolizer/llvm-nm on its engine_usa.dll (it keeps its COFF symbol table). `BRAWL_NO_HANG_WATCH` turns it off.

Run for real (Windows, dev launcher from this branch against local staging, a test profile on E:, releases from `PPO_EMISSARY_RELEASES` packed from the recomp build at 771c27b): Play installed v0.7.1 over v0.7.0 before starting it; the recomp booted to P+'s online menus logged in (mm: `online code=ACOR#102`); Create room (room JRTZ), a Direct (character select vs PEBB#101) and Play unranked reached it; with v0.7.2 staged while it ran, Play unranked closed it (idle, exit 0) and started v0.7.2 with the queue request; hosting an Other Games room closed it and Dolphin hosted the room; with its game files missing Play used Dolphin with the toast; quitting the launcher closed it. Not run: Linux, a recomp in a match or a set when a click comes (unit tests only), a real GitHub release, macOS.

## 13. UX pass (2026-11-24)

After the UX pass of the whole flow: the Add-ons card's own description, a switch on it that mirrors "Play Project+ with", the way to it glowing once, set-up progress where P+'s first set-up shows, and Project Punch's popup when Play needs it first.

**Add-ons card** (`emissary_setting_view.tsx`): the description ("Play P+ as a native PC program instead of Dolphin. Uses Brawl Online's netcode, you can cross-play with Dolphin players. "Other Games" rooms still use Dolphin. Made by kalomaze"), a switch labelled **Emissary** (on) / **Dolphin** (off) that is Settings > Game's "Play Project+ with" (disabled while the game is open, as the radio is), Installed and Latest (no Status row: a line only for needs disc / needs files / unavailable / a release without online play), no Program or Game files rows, the download button with both sizes, and "Keep up to date automatically" without its description. "Play with it in Settings > Game" is gone. Remove still sets Play back to Dolphin (`emissary/src/setup.rs`). Card 797 (2026-11-25): the Emissary/Dolphin switch and the auto-update switch, now "Update automatically", sit on one line under Installed/Latest, above the buttons (Open folder, Remove). Card 2026-11-26 (a first-time player could not tell which side of the Dolphin/Emissary switch enables the recomp): the bar is labelled "Play Project+ with" (Settings > Game's words), its sides are **Dolphin** | **EmissaryRecomp**, and it shows only once a release is installed. The first Download on the card turns it on: when that install finishes and the release can play online, Play Project+ with becomes EmissaryRecomp (not while the game is open; an update or Prepare game files leaves the choice alone).

**Settings > Game**: "EmissaryRecomp is a recompiled version of SSBB for native compatibility. Experimental. "Other Games" still use Dolphin." ("Until it is set up, Play uses Dolphin" and the replays exclusion are gone.)

Settings review (2026-12-11): Settings > Game's "Play Project+ with" row shows the Add-ons card's description, and both say "Smash" where they said "P+", as it plays every game now: "Play Smash as a native PC program instead of Dolphin. Uses Brawl Online's netcode, you can cross-play with Dolphin players. "Games" rooms still use Dolphin." (`AddonsSettingsMessages.emissaryDescription`).

**Play before it is set up** (`use_play.ts`, `emissaryNeedsSetUp`): with Play Project+ with = EmissaryRecomp and nothing installed (or its game files missing or being extracted), Play (and a room, Direct or queue hand-off, which go through it) opens EmissaryRecomp's popup (`emissary_dialog.tsx`): Project Punch's popup, the same layout and words ("You do not have it downloaded.", Download, the progress with Cancel, then Play vN). An installed release downloading its update is not this: main waits for it as before (§12). Other fallbacks (a release without online play, an update that failed) keep the toast.

**Progress** (`sidebar.tsx` `EmissarySetupStatus`): while Play is set to it, its download or extraction shows in the sidebar's set-up slot, as P+'s first set-up does: "Downloading Emissary N%" by the bytes that came over the network (unpacking stays full), then "Extracting game files N%". The card and the popup show the same job.

**Update** (`use_emissary_update.ts`; the same place as the launcher's own update, named Emissary): while Play is set to it and a newer release is out, downloading or downloaded, the same slot holds the launcher update's button with "Emissary" before the versions: "Update" / "Emissary v0.7.6 → v0.7.8", "Update 43%" while it downloads (Play's own update before a start, the auto-update, the game's Update Now or this button), the ring with that tooltip when folded. A click downloads it (staged while the game is open); a release already downloaded and waiting for the game to close opens Settings > Add-ons instead. A failed download is a toast with the card's error. The launcher's own update and Dolphin's set-up steps come first; after the download, Play's remaining steps say "Updating Emissary".

**The way there glows once** (`use_emissary_hint.ts`, localStorage `EMISSARY_ADDONS_SEEN`): until Settings > Add-ons has been opened on this computer, the sidebar's Settings button (or the folded tools' menu button), then Settings' Add-ons entry, then the card (on that first visit) glow in the profile hint's gold; a new install or an update to this launcher starts with it unseen. Not on a computer without releases (an Intel Mac).

**In the recomp** (EmissaryRecomp `brawlonline/ux`): in the build with Brawl Online's core, F10's options menu has Resume, Graphics, Audio, Controls and Quit Game only: the recomp's own Online, Gameplay (fast-forward, fast menus, save states), Cheats, Mods and System (its updater and restart) are left out, and nothing restarts the program in game (a restart was a new process the launcher didn't know, started without the core's stop). The game always runs at its own speed there (fast menus off). The title card never says "Press Enter to start!" (no press was needed or read: it lifts by itself once the boot shaders are ready); while they compile it says "Compiling shaders... N to go". The game always boots widescreen with the core (SCGetAspectRatio = 1): F10's "Original 4:3" is the plugin's picture shape as on Dolphin, and a 4:3 aspect_mode saved in game can no longer boot the game's Wii aspect at 4:3 (the screen KO desync of 18e14c7a); the "after a restart" note is gone with it. ImGui's display-scale crash fix (e84faa8 from `brawlonline/modes`) is in.

**Any screen shape, for real** (the bug fixed rather than the shape limited to 16:9; the game camera stays 16:9). A 4:3 picture squeezed P+'s menus into ovals, and so did every shape but 16:9, in matches too (Fill Window at 21:9 stretched them). Two breaks, both fixed: the core's standalone compat had no presenter (`core/compat/src/Compat.cpp` `g_presenter` was null), so GameBridge's PutAspect always told the plugin 0 and it drew Brawl's own 16:9; and the recomp's GX HLE sent GXSetProjection to Aurora at once and kept nothing in the guest's GX state, where the plugin changes the projection (the SDK sends that state with the next primitive), so the change never reached the picture. The recomp (`brawlonline/ux` 06ab751) now keeps the projection and the viewport in the GX state as the SDK does and sends the GX state's projection to Aurora before each draw when it changed there. The cameras stay 16:9 on every machine; only the six numbers in the GX state differ, as on Dolphin. Checked with replay 004.brep through the core's playback at 4:3 and at 21:9 Fill: every frame's checksum matches (6,558 each), the stage drawn in proportion with more above and below or at the sides, the ONLINE menu's buttons round. Screenshots: `run/artifacts/emissary-ux/2*.png`. A release needs the core lock moved past this commit (brawl_online.lock). The card in E:\emissary\live has a pre-v12 plugin (LOCAL 0xF4, no shape field): tests of this need the current PPOnline.rel on the card.

## 14. Video settings (board card 774; recomp `brawlonline/video-settings`, 2026-11-24)

Sarah picked these from Melee Unlocked's Video page (github.com/Hero88go/melee-unlocked, GPL-3: the ideas, none of its code): anti-aliasing and anisotropic filtering, quality presets with defaults from measurements ("DEFAULTS MATTER MOST": a first-time player changes nothing), V-Sync that turns itself off on a G-Sync/FreeSync screen, and sharpening/brightness/contrast/vibrance in the present pass. All of it is display only: nothing reaches the game's memory, so players' choices can't desync. Checked: recomp-vs-recomp Direct sets (two switching resolution, MSAA, anisotropy and bloom live every 7-9 s on both sides, one on the first-start defaults; 34,855 checksums) and a crossplay set against Dolphin with the recomp at 4K, 8x MSAA, 16x anisotropic, sharpening 60%, brightness +10, vibrance +20 (10,047 checksums), 0 mismatches.

**Options (F10) > Graphics**, in order: Display, **Quality** (LOW / MEDIUM / HIGH / ULTRA, CUSTOM once a row differs), Resolution, **Anti-aliasing** (OFF / 2X / 4X / 8X MSAA), **Anisotropic filtering** (1X-16X), Aspect ratio, Frame rate, **V-Sync** (AUTO: OFF / AUTO: G-SYNC / AUTO: ON / ON / OFF), Bloom, **Sharpening** (0-100%), **Brightness**, **Contrast**, **Vibrance** (-50..+50), then the rest as before. Every row applies at once (MSAA at the next frame boundary). New text, for Sarah's review: Quality's hint "Sets resolution, anti-aliasing, texture filtering and bloom together."; V-Sync's hint is the original one alone (its added "Auto: off on a G-Sync or FreeSync screen." went when auto became off everywhere); the anti-aliasing and anisotropic hints are Dolphin's own; the picture rows reuse the volume rows' "Left and right change it."

| Preset | Resolution | MSAA | Anisotropic | Bloom | GPU ms/frame, RTX 4070 |
|---|---|---|---|---|---|
| Low | 1x (480p) | off | 1x | off | 0.32 |
| Medium | 1.5x (720p) | off | 4x | on | 0.37 |
| High | 2.25x (1080p) | 4x | 4x | on | 0.61 |
| Ultra | 4.5x (4K) | 4x | 16x | on | 2.55 |

Every preset keeps 60 FPS (the in-between frames are experimental and cost a frame; card 771's Predict mode may change that). **First start** (no resolution, MSAA or anisotropy in Config.toml, as the launcher's Config.toml has none): Low on an integrated GPU or one with under 3 GiB of its own memory, else High. Aurora reads the device's type and memory from Vulkan itself (SDL_GPU passes neither on), so `GraphicsInfo::Integrated()` now works on Windows and Linux too, not only Apple silicon. The first start's preset is the only thing integrated graphics change: the old cap that rendered at 1080p for the session at every start whenever the saved resolution was higher was removed (board card, a Strix Halo laptop player: their raised resolution came back as 1080p at each start). A saved resolution above 1080p on integrated graphics is always the player's own pick (the old default was 1x, a first start there is Low), so it is kept.

**Measurements** (Windows' per-process "GPU Engine" 3D utilization during a recomp-vs-recomp set, each setting 9 s; the GPU's own time per 60 Hz frame, for the game picture): 480p 0.32 ms, 720p 0.37, 1080p 0.47, 1080p + 2x/4x/8x MSAA 0.59/0.61/0.94, 1080p + 16x anisotropic 0.47 (free), 1440p + 4x 1.08, 4K 1.38, 4K + 2x/4x/8x 1.98/2.55/~4.0. Most of the low end is fixed work (copies, bloom passes), not pixels. No weak GPU could be measured: the 9800X3D's integrated Radeon is off in the BIOS (Windows lists only the RTX 4070). An integrated GPU has roughly 1/6 (Radeon 780M) to 1/40 (older Intel UHD) of the 4070's bandwidth and compute, so Low (~2-13 ms) fits everywhere, High (~4-24 ms) not on the weakest: hence Low for integrated.

**Anti-aliasing:** aurora already drew the EFB multisampled and resolved it at the end of every pass (before every EFB copy and the display copy); only the setting was missing. A change rebuilds the render targets at the next frame boundary (as a window resize does) and queues the cached pipelines again at the new sample count (pipeline_cache.bin records keep the count they were drawn with; the boot prewarm also queues them at the current count). Two things can't work multisampled under SDL_GPU (it can neither sample nor resolve a multisampled depth target): an EFB depth copy keeps its last contents (logged; it used to end the game) and depth peeks return nothing (logged). Neither showed up in Brawl across the test sets' stages.

**Anisotropic filtering** works like Dolphin's enhancement: every mipmapped, linearly filtered texture gets it (with linear mip blending), whatever the game asked for (before, aurora's fixed 16x applied only where the game itself asked for anisotropy).

**V-Sync, AUTO** (a fresh Config.toml says `vsync = "auto"`; `true`/`false` are the player's own choice): **off on every platform** (since 2026-11-25; until then auto was on unless G-Sync was detected), except on a screen that follows the frames when the frame rate reaches 96% of its refresh (it would tear there), which turns it on. The row shows AUTO: OFF, AUTO: G-SYNC (off, G-Sync detected) or AUTO: ON. Detection (runtime/src/display_refresh.cpp, Windows): a thread samples D3DKMTGetScanLine for the window's screen ~300 times a second; a fixed-refresh screen is in its vertical blank ~5-14% of the time (the LG windowed), one that follows 60 frames at 144 Hz ~60% (the AORUS borderless with FreeSync: 55-66%; the LG read 72-73% while another program drove it fullscreen with G-Sync); two one-second windows in a row decide. A windowed game is composed by DWM and can't tear either way. Screens under 75 Hz stay "unknown" (V-Sync stays off), as does every screen on macOS and Linux (no detector there). With V-Sync on, the present mode is now **Mailbox** when the swapchain has it (else Fifo, as before): no tearing, and a frame waiting for the screen is replaced by a newer one instead of queueing behind it. Under gamescope (SteamOS Game Mode on a Steam Machine or Deck; `GAMESCOPE_WAYLAND_DISPLAY` set) V-Sync on is **Fifo**: gamescope's WSI layer hands the compositor Mailbox as an async present, which tears like Immediate whenever Steam's Allow Tearing is on (gamescope wlserver.cpp `wlserver_surface_is_async`), so only Fifo waits for the vertical blank there (bug #748, 2026-12-16: V-Sync on still tore on a 60 Hz TV; the log says `V-Sync: Fifo under gamescope`). Measured present-to-screen (PresentMon, replay 001): windowed on the LG at 240 Hz, Fifo and off are the same (DWM composes both; p50 ~7 ms on a quiet desktop); borderless on the AORUS (independent flip, FreeSync) p50/p95: Fifo 1.86/3.23 ms, Mailbox 1.58/3.24, off 1.34/4.24, auto (off once detected) 1.10/2.41. A fixed-refresh fullscreen screen, where Fifo's queue costs most, was not available here (both fullscreen-capable screens run G-Sync).

**Frame rate above the screen's refresh** (2026-11-25: players were stuck at 120 fps with V-Sync on or off): since card 805 the inserted frames were held to the screen's whole refreshes per game frame, so every 120-179 Hz screen (144 and 165 Hz monitors) played 180 and 240 as 120. Recomp d450ff2 (brawlonline/windows-build) keeps that cap only where a present waits for the screen (macOS, which presents on the game's thread, and Fifo); elsewhere a screen slower than the setting gets every frame at its own time and shows the newest at each refresh (240 on 144 Hz: ~144 different pictures instead of 120), as a game running uncapped does. The game itself reads input and runs at 60 either way, so this is smoothness only, not latency. Measured: 240 on the AORUS at 120 Hz presented 120 a second before, 236-240 after, game at 60; with Fifo the cap still applies.

**Display EXCLUSIVE's refresh** (bug report #419, LUCA#19, v0.7.8, RTX 3060 + Samsung Odyssey G40B 240 Hz with G-Sync, V-Sync off, Interpolate 120: "If i play the recomp version above 60FPS, my monitor always gets weird flickering issues bc of Adaptic-Sync ... only a issue with this recomp"): exclusive fullscreen switched the screen to the mode closest to the frame rate, 120 Hz for 120 frames a second, so the frames (117/s presented in their log) came at the fastest refresh the screen can follow; there a G-Sync / FreeSync screen goes in and out of following them and flickers, where other games leave it at 240 Hz far above their frames. Aurora `window.cpp` `multiple_refresh_mode` now takes the fastest mode at the desktop's size, up to the desktop's own refresh, that is a whole multiple of the target (239.76 counts as 2 x 120), and falls back to the closest one only when none is: on a 240 Hz screen 60, 120 and 240 all keep 240 Hz (a fixed-rate screen still shows each frame an equal number of refreshes), on a 144 Hz one 120 still takes 120 Hz and 180 takes 144. Checked by listing what the old and new rules pick on this PC's four screens (the LG 240 Hz: 60/120 -> 239.97 Hz, was 59.95/120); the flicker itself can't be seen from here.

**Display EXCLUSIVE never above the desktop's refresh** (bug report #429, LAMP#56, v0.7.9, Linux Mint 22.3, GTX 1060 3GB, a 1920x1080 screen: "my monitor turned off when enabling a setting on emmisary. i think it was the refresh rate option and my monitor could not display that so it black screened and i had to restart because it does not auto revert to a lower refresh rate"): with Frame rate 120 FPS they picked Display FULLSCREEN; the screen lists no 120 Hz mode at that size, so the fallback took SDL's mode closest to 120, `Exclusive fullscreen requested at 1920x1080 60.010 Hz`, the screen went black and the game ran on unseen until they closed it (exit 0 about 50 s later; the screen came back with the desktop's mode). Both rules could go above the desktop's refresh (the multiple's ceiling was the target's, and SDL's closest mode has none), yet the desktop's mode is the one mode the screen is known to show: the system lists modes it may not (an EDID timing the cable or the screen can't carry, or one a hair faster, 60.010 next to 60.000). Aurora `exclusive_mode.hpp` `pick_exclusive_mode` now looks only at modes at the desktop's size no faster than its refresh: the fastest whole multiple of the target, else the closest to it, else the desktop's own mode (which also wins ties). A 240 Hz screen still keeps 240 Hz for 60 and 120, a 144 Hz one still takes 120 Hz for 120; a screen whose desktop runs at 60 stays at 60 whatever the frame rate, so a faster screen needs its desktop set to its refresh first. The log line names the desktop's refresh as well. Their log doesn't say the desktop's refresh, so whether 60.010 Hz was faster than it is inferred, not seen. Checked by `aurora-main/tests/exclusive_mode_test.cpp` (the #429, #419 and 144 Hz lists) and by compiling `window.cpp` with the build's flags; the exe was not built or run. The saved `display_mode = "exclusive"` goes black again at their next start on v0.7.9; F11 there switches to a window without seeing the screen.

**Display EXCLUSIVE on Linux makes no mode switches** (bug report #885, JAM#302, v0.7.31, Ubuntu 24.04 on X11 with i3, RTX A5000 Laptop on NVIDIA 580.196.07, two screens, Exclusive at the desktop's 2560x1440 120 Hz: the whole computer froze, mouse included, whenever the game was busy; the same player's #874 and #880, the launcher hanging and losing what they typed, look like the same thing): every one of their three Exclusive runs has `Presentation job took` ~2000 ms lines (the present itself, so the game's frame waited as long), and every one sits at a `Window out of focus` / `Window in focus` line, up to nine in a row while the game was unfocused on the character select. SDL's default (`SDL_HINT_VIDEO_MINIMIZE_ON_FOCUS_LOSS` = auto) minimizes an exclusive window when it loses the focus, and minimizing gives the screen the desktop's mode back: on X11 an XRandR mode set at each focus change (clicking the launcher on the other screen, then back on the game), which on NVIDIA stalls the whole X server for about 2 s. In their first run SDL's switch timed out under i3 (`no window becoming fullscreen; reverting`), the window was never really exclusive, and it shows one such present in an hour of being unfocused. Aurora `window.cpp` now sets that hint to 0 on Linux (an Exclusive window stays up when another takes the focus; Wayland only emulates mode switches and had it off already), and an Exclusive whose `pick_exclusive_mode` pick is the desktop's own mode (`is_desktop_mode`) goes fullscreen at the desktop's mode with no mode of its own, so SDL makes no switch for it at all (the log line ends `: the desktop's mode, kept without a mode switch`). An Exclusive that does change the refresh (a 144 Hz desktop at 120 Hz for Frame rate 120) still switches once when it starts, and no longer at focus changes. Windows and macOS are unchanged. Checked by compiling `window.cpp` with the build's flags as is and with the Linux branch forced on, plus the mode rules (`tests/exclusive_mode_test.cpp` `DesktopModeIsKnown`, run here as a standalone program); not run on Linux, and the freeze can't be seen from here.

**Display EXCLUSIVE on Windows is no longer minimized when it loses the focus** (a player on Discord, 2026-12-25: the game "randomly alt tabbing", better in borderless and with the launcher minimized; bug report #760 asked for the same when clicking on another screen). It is SDL's same default as on Linux above: any program that takes the focus, for however short a time, threw an exclusive game off the screen, and a controller player gets no help from Windows against that (its lock on taking the foreground runs out some time after the last key or mouse input). Aurora `window.cpp` sets the hint to 0 on Windows too, so an exclusive window behaves as a borderless one: it stays up, the program switched to comes over it, and a refresh of its own stays set until the game leaves Exclusive. Which program took that player's focus is not known. The launcher's page is not it as far as tested: in the background, with Windows told to let any program take the foreground, `focus()` on a text box and on a button, `window.focus()`, removing the focused element, and redrawing took no focus. Its own code asks for the foreground only for an opened link or file and for windows the player opens. Checked with the game's SDL3.dll and a bare exclusive window at the desktop's mode: minimized when another window took the focus with the default, still up at its place with 0; `window.cpp` compiles with the build's flags. Not run in the full game, nor with Vulkan or Direct3D 12 presenting.

**The 2 s desktop freezes on NVIDIA with X11 go on without mode switches** (bug report #960, JAM#302 again, launcher 0.2.64, v0.7.33 with the change above): the mode switch was not the cause, or not the only one. Their v0.7.33 runs log `the desktop's mode, kept without a mode switch` and still have up to 14 `Presentation job took` ~2000 ms lines, all of it in the present, mostly while the player uses the launcher on the other screen, five in a row at worst. Some come with the game still focused, and their replay runs, plain borderless fullscreen with no focus change, have one too. Of the 303 recomp logs in Linux bug reports #400 to #960 (a run can be in several), only this PC's have such presents (56 of its 95), and it is also the only one known to be NVIDIA on X11: NVIDIA on Wayland and Mesa on X11 have none. So the wait is in NVIDIA's X11 driver, which holds the X server (and the mouse) with it. Fullscreen page flipping being interrupted is the suspect, not proven: the driver's README has no per-program switch for it, and `nvidia-settings -a AllowFlipping=0` turns it off for the whole desktop until the X server restarts. Nothing in the recomp is changed. That driver logs to the X server's log, which reports did not have (`gpu-driver-events.txt` said none), so a Linux logs zip now has `xorg-log.txt` (errors, warnings and NVIDIA's lines) and the kernel log's `nvidia-modeset` lines.

**The same freezes with the X server's log** (bug report #1036, JAM#302 again, launcher 0.2.69, v0.7.35: the game runs well, but between sets, at "Press START to search", the computer is unresponsive every other second). The last two online runs in that report have 31 `Presentation job took` ~2000 ms lines: 28 with the focus elsewhere, and all but one on the character select, the stage select or in between. In the last run ten fell between 13:46:10 and 13:46:53 while the game waited on the character select, and the X server's log (its first report here) has "your system is too slow" at the same time, up to 1.1 s late. The one in a match came as the focus left the game. The X log also shows the setup: the NVIDIA card is a GPU screen (`NVIDIA(G0)`, no screen of its own), so another chip, by the hardware Intel's, runs the desktop, and the NVIDIA card renders the game and drives the external monitor for it (PRIME). The driver logs no error, and what sets the stall off is still not known. The Linux recomp runs in reports #961 to #1036 have no other PC with such presents, and no other NVIDIA card on X11. The recomp has no workaround: one that showed no frames for a while after such a present (recomp 35ff3b8) was taken out again, as one PC's driver trouble is not worth presenter code for everyone. For the player: Display WINDOWED, `nvidia-settings -a AllowFlipping=0`, or a Wayland session (no NVIDIA PC on Wayland has shown it).

**Even frames on a G-Sync / FreeSync screen** (bug report #428, LUCA#19 again, v0.7.9 with the fix above: still flickering with Vulkan and Direct3D 12, at any frame rate, "by far the worst" at 60, gone with Adaptive-Sync off in the monitor; their three logs: Exclusive at 239.76 Hz, the screen detected as following the frames each time, one run at 61 fps with offline matches): on such a screen each refresh lasts as long as the gap since the last picture, so uneven gaps change the picture's brightness frame to frame, which is VRR flicker. Only a match's frames were held to their due time (the present hold of section 23); in the menus and offline play every frame showed the moment it was sealed, a few milliseconds early or late with what that frame cost, and Interpolate's slots started from the seal even in a match. Now `vi.cpp` gives every live frame its due time while `DisplayRefresh::VariableRefresh()` is 1 (menus and offline play as well; fixed-rate and undetected screens are unchanged, so offline latency there is the same), and Aurora starts Interpolate's slots from the held time when the frame has a due time, as Predict's. The cost on such a screen is the hold's (about 1 ms offline, where frames are seldom late). Checked by compiling the two files with the build's flags; the full exe was not built or run, and the flicker can't be seen from here.

**Picture adjustments** (aurora `draw_present_picture`): the game picture's draw into the window (not the menus over it) goes through a second pipeline while any adjustment is set: contrast-adaptive sharpening over the four neighbours on the coarser of the picture's and the window's pixel grids, then brightness, contrast and vibrance (saturation that lifts dull colours more) in the game's gamma space. Neutral settings use the plain copy.

**Config.toml `[video]`:** `msaa` (1/2/4/8), `anisotropy` (1/2/4/8/16), `sharpening` (0-100), `brightness`/`contrast`/`vibrance` (-50..50), `vsync` (`"auto"`, `true`, `false`). **Test hooks:** `BRAWL_VIDEO_SWEEP="scale:msaa:aniso:bloom,..."` (+ `BRAWL_VIDEO_SWEEP_SECONDS`) steps through settings over the matches, logging QPC and pid; `BRAWL_OPTIONS_TAB=1:9` opens a tab with a row picked; `AURORA_CAPTURE_PRESENTED=1` makes shots.txt captures the presented picture; `AURORA_GFX_FLAGS=fifo` keeps Fifo for V-Sync; `BRAWL_LOG_VRR=1` logs every detector window. Screenshots and before/after crops: `run/artifacts/emissary-video` (local, ignored).

## 15. Dolphin's controls (2026-11-24; recomp `brawlonline/dolphin-controls`)

The recomp's Controls page could not hold a Dolphin layout, such as several buttons or combinations on one stick axis (a keyboard player's diagonal C-stick). Most players already have their controls set up in Dolphin, and Dolphin's window covers every controller, so the recomp opens Dolphin's controls window and plays what it saves, while the game runs.

**What the recomp plays.** With Brawl Online's core on, the recomp reads the netplay User folder's `Config/GCPadNew.ini` (the file Dolphin's Controllers window writes) and Dolphin.ini's `[Core] SIDevice0-3`, per GameCube port:

| Dolphin.ini SIDevice | The recomp's port |
|---|---|
| 6, standard controller | Dolphin's GCPad for that port: any device line, every expression (`|`, `&`, `!`, functions, backticked names), sticks with modifier and range, dead zones, calibration and gate, mixed triggers and their threshold, Always Connected, Rumble/Motor |
| 12, GameCube adapter (Dolphin's default) | the recomp's own reading, as before (the adapter reaches it through SDL): each controller's own stick and trigger bytes, less its origin, as Dolphin's adapter gives them (below) |
| anything else (None, ...) | no controller |

**The adapter's values (2026-11-26, recomp 64b2a12).** A box controller player's modifiers did not work in the recomp (other coordinates than Dolphin's; shield drops and pivots failed): SDL's GameCube driver stretched each axis from the range it had seen (128 +-88 at first) to the whole range, and aurora's dead zone (8000 on each axis alone, about 21 of 127) zeroed the small components, so (-7, -56) reached the game as (0, -81) and 80 as 116. Now the vendored SDL sends the Wii U mode adapter's bytes as (byte - 128) * 256 and marks the joystick (`WiiCompiled.gamecube.raw_axes`, aurora cmake/AuroraSDL3Patches.cmake), and aurora's PADRead (pad.cpp `read_gamecube_raw`) gives the game those bytes with no scaling or dead zone, less the origin taken 50 ms after the controller shows up, clamped as the SDK's PADRead does. Remapped axes, PC mode adapters and an SDL without the patch read as before.

Without a GCPadNew.ini (Dolphin never saved one) the recomp keeps its own controls. Real Wii Remotes are still the recomp's own (WiimoteNew.ini's emulated Wii Remotes are not read). The input gate is Dolphin's: the controls count while the game window has focus, or always with `[Input] BackgroundInput = True`. While the chat box has the keyboard, a keyboard and mouse in Dolphin's controls read nothing, as in Dolphin (core/ui's `block_keyboard_mouse` hook, which the recomp set only from bug report #607: before it, a port played on the keyboard took the chat's keys, so typing moved the character select's hand to that port and the Enter that sent a line, its START, locked in from it; the next game played that port). Controllers play on.

**How: Dolphin's own code, not a copy of its behaviour.** core/standalone builds `brawl_online_dolphin_input` (`BrawlOnline/DolphinPads.h`, `core/compat/input/`) from Dolphin's sources as they are: Core/HW/GCPadEmu.cpp (P+'s GCPad, its stick ranges too), InputCommon's ControlReference (the expression parser), ControllerEmu (sticks, buttons, mixed triggers, numeric settings), ControllerInterface (devices, ids, the devices-changed hook), and on Windows its DInput (keyboard and mouse, joysticks), XInput and force feedback, and its WGInput (Windows.Gaming.Input) in `core/compat/input/WGInput.cpp`: Dolphin's WGInput.cpp with the C++/WinRT calls written out over the WinRT ABI headers llvm-mingw does have (combase.dll looked up at start), the same device names (`WGInput/0/Xbox One Game Controller`), controls, motors and hot-plug events; left out are the SimpleHaptics outputs of controllers without IGamepad and the Battery input. As in Dolphin, WGI reads nothing while the game's window is not in front (bug report #352: a player's Dolphin controls on a `WGInput/` device read nothing in game before this, while the recomp's own menus, on SDL, worked). Only what Dolphin does around them is new: InputConfig::LoadConfig's read (no per-game profiles), Core::UpdateInputGate's gate, a reload when GCPadNew.ini or Dolphin.ini change. SDL gamepads are Dolphin's SDL Gamepad class (SDLGamepad.cpp, the same SDL 3) over the recomp's SDL: Dolphin's SDL backend runs SDL on its own thread, which would take the recomp's events, so `SyncSdlDevices` compares SDL's joystick list instead (twice a second). Stand-ins for what core/standalone leaves out: Common/HRWrap.h without C++/WinRT, the DSU client (off), WiimoteReal, Core/Host.h's two focus questions. MinGW's xinput.h lacks XINPUT_DLL (set to xinput1_4.dll). Dolphin's Common/CompatPatches.cpp is in too. EZFRD64.DLL, the force feedback driver that comes with cheap third-party gamepads (`C:\Windows\USB_Vibration`), keeps pointers to its own heap in 32 bits, so its winmm timer thread crashes once that heap is above 4 GB, as it always is in a 64-bit process with high-entropy ASLR (bug report #367: 0xc0000005 in EZFRD64.dll seconds into every start, once DInput force feedback loaded the driver). Dolphin.exe installs the patch (the DLL's HeapCreate import made to reserve its heap below 4 GB) from MSVC's `.CRT$XCZ` start-up; with llvm-mingw, DolphinPads.cpp calls EnableCompatPatches from its own start-up, before SDL or the devices can load the driver. SDL 3.4 turns off its own DirectInput force feedback when it finds the DLL. The recomp's sparse fetch (tools/fetch_brawl_online.py) now takes `dolphin/Source/Core/InputCommon/` and Core/HW/GCPadEmu.*; a core from before this has no library and the recomp keeps its own controls.

**In the recomp:** the runtime's pad read (hle/input/pad.cpp ReadLocalPads, after aurora's PADRead and the runtime's bindings) passes the four ports to `BrawlOnlineCore::ApplyDolphinControls`; the core side (`brawl_online/brawl_online_dolphin_controls.cpp`) reads Dolphin's devices at most every 4 ms. The game's motor command goes to the port's Rumble/Motor (GCPad::SetOutput) for a port Dolphin drives. The log says `[brawl-online] Dolphin's controls: on (Config/GCPadNew.ini)` and each port's SIDevice and device line.

**Dolphin's window over the game.** The launcher passes `BRAWL_ONLINE_DOLPHIN` (the netplay Dolphin's executable) with the recomp's start (`DolphinManager::launch_emissary`). F10 > Controls then has **Controllers** / OPEN, which starts `Dolphin.exe -u <netplay User> --controllers`, as the launcher's own "configure controllers" does; the row is greyed while that window is open. What it saves (on each change and when it closes) counts within a second, in game. On a port Dolphin drives, Controls shows Player, Vibration, Controllers and Wii Remotes only (the recomp's own keys and buttons would do nothing there), and Player's hint names Dolphin's device ("Controller on this port: DInput/0/Keyboard Mouse.": the existing words without "Every pad is set up automatically."). New text for Sarah's review: the row's name "Controllers" (Dolphin's own name for that window's button); "OPEN" is the other OPEN rows'.

**Checked:** `brawl_online_dolphin_pads_probe --selftest` (core/standalone) plays scripted keys through a GCPadNew.ini as Dolphin writes it: the player's layout (O on both `C-Stick/Up = I | O` and `C-Stick/Right = L | O`) gives the C-stick at 193,193 for O, the same as I and L together, 220 for one direction (C gate 0.7221); the modifier at 50% halves the control stick (229 -> 178); A + Start, L digital and analog, `` `1` & !LSHIFT `` on analog L; nothing without focus; an edit saved while it runs is read. On this PC the probe lists Dolphin's `DInput/0/Keyboard Mouse` and reads Sarah's netplay GCPadNew.ini (adapter on every port: the recomp's own reading). The window: started over a scratch User folder with the launcher's arguments, a second open refused while it showed, its save read again after it closed. In the recomp (a scratch User folder with SIDevice0 = 6 on `DInput/0/Keyboard Mouse`, C-Stick Up and Right also on the constant `'1'`): `Dolphin's controls: on`, port 1's C-stick at 193,193 as in the probe, and F10 > Controls as above (`run/artifacts/emissary-dolphin-controls`). A bare `1` in an expression is the keyboard's 1 key, in Dolphin too; a constant is `'1'`. `BRAWL_LOG_DOLPHIN_PADS=1` logs each port's pad when it changes.

## 16. Updates while it runs (2026-11-26)

A player on stream did not know how to update the recomp, and a check every 30 minutes left a running game on an older release for up to 30 minutes. So the server says whether the recomp is current in its replies, as it does for Brawl Online's games; a dismissable toast in the corner offers Update Now; the automatic update still runs when the game closes even after the toast was dismissed; an older release does not start, auto-update or not; and the update shows under Play.

What confused players before: a release with a newer core made mm refuse the recomp with "Close Dolphin and update to 0.2.10", the wrong program and the core's version, which a recomp player never sees (its own is v0.7.x).

**The server tells the game.** mm reads the latest release every minute (with the last answer's ETag, so an unchanged release costs nothing of GitHub's 60-an-hour limit) and keeps its tag. A recomp older than it gets `emissary-update {version}` on its online connection, as it comes online and as soon as mm reads a new release (`docs/rooms-protocol.md`). That is one small message per running recomp per release over a connection that is open anyway: less than any poll (a launcher asking every 30 s would be 120 requests an hour per player, and GitHub would refuse it after 60), and sooner. mm's refusals for an outdated core now say "Close Emissary and update to v0.7.3".

**In the game** (core/ui `OnlineChatUI.cpp`, so both engines' builds have it, though only a recomp is told): a small box in the bottom-right corner of the picture, "Update Available", "v0.7.1 → v0.7.2" (the running engine's version and the new one), an **Update Now** button and an X. Only while the game is idle (menus, a character select, a room between games): never in a match, a search or a set. The X hides it until a newer release; the auto-update still applies the release when the game closes. Update Now turns into "Updating" (disabled) and writes the time into `game-status.json` (`emissaryUpdate.requested`, `docs/rooms-game-interface.md`).

**The launcher** (`launcher/src-tauri/crates/emissary/src/update_watch.rs`, read every 2 s while the recomp runs):
- A version the game heard of that it hadn't: GitHub is asked at once, and with "Update automatically" on, the release downloads beside the game (staged), as the 30-minute check would have later. It applies when the game closes, or at the next room / Direct / queue click while it's idle, as before (§12).
- Update Now: the release is downloaded if it isn't yet (waiting up to 10 minutes for GitHub to list it: its cache trails mm by a minute), then the game is closed as soon as it is idle (`close_emissary_for_update`), and the page's Play starts the new version (`emissary_relaunch`, so Play's progress and fallbacks show as for a click). A game the player closed meanwhile is left closed (the staged release applies); one that stays busy for 10 minutes is left running.
- An Update Now older than 2 minutes when the launcher first reads it (the launcher started after it) is left alone.

**Never an old version at start**: Play already asks for the latest release (when the last answer is over a minute old) and downloads a newer one before the game starts, whatever "Update automatically" says (§12, `prepareForPlay`). Only an unreachable GitHub (5 s) or a failed download starts what is installed (the latter with Dolphin, and a toast).

**Home**: under the Play page's launch button, while Play plays with EmissaryRecomp, a small grey line "Emissary v0.7.1", or "Emissary v0.7.1 → v0.7.2" while a newer release is out or downloaded; it opens Settings > Add-ons (`play_page.tsx` `EmissaryVersion`). It says "Emissary" (`emissaryShort`; it said "EmissaryRecomp" until 2026-12-01); the version arrow is the launcher update button's. The line is centred one line under the button and does not wrap: release tags (`/releases/latest`, never a pre-release) are `vX.Y.Z`, 121-147 px for "Emissary v0.7.8 → v0.7.9" to "Emissary v0.10.12 → v0.10.13" under the 166 px "Launch Project+" button; staging's `vX.Y.Z-staging.<time>` tags (387 px for both) run past it.

**Patch notes** for EmissaryRecomp are the launcher's changelog feed's (`docs/design/changelog.md`, "EmissaryRecomp").

New strings for review: in game, "Update Available", "Update Now", "Updating" (the launcher's Play button word); mm's "Close Emissary and update to {version}" / "Close Emissary and update".

The recomp gets the box with its next core pin (Push both); the launcher and mm parts work for it from their own releases (mm's new wording reaches today's v0.7.1 as soon as the server deploys).

**Checked:** mm `a_running_recomp_hears_of_a_new_release` (told on hello and on a new release, not twice, not a recomp on it, a development build, a platform without a download or a Dolphin; the refusal's words) with the versions tests; core `RoomMessages.EmissaryUpdate` (the version is `v` and digits only) with the Rooms / chat / quick chat tests; launcher `update_watch` tests (download on a new version with auto-update and not without, Update Now downloads, waits for GitHub, closes once idle and plays again, gives up on a busy game, leaves a closed game and an old request alone); the box captured in a windowed harness Dolphin (D3D11, 1280x720) with the harness op that stands in for mm's message (`rooms_request op=emissary_update version=v0.7.2`): shown on the menus, gone with the screen set to a match and back after it, Update Now turns it to "Updating" and writes `requested` into game-status.json, the X hides it. Our Dolphin's engine version is a commit, so there it reads "v0.7.2" alone.

## 17. The options menu, a UI pass (2026-11-26)

A UI pass on the recomp's in-game options menu: the settings stay; overflowing text, a volume slider awkward with a mouse or keyboard, no controller support and a low-resolution look are fixed, in the Emissary colours. Recomp `brawlonline/windows-build` f697a9f (merge of `brawlonline/ui-pass` 0b5c904; local, not pushed, staging not rebuilt): `runtime/src/netplay/menu_kit.h`, `settings_menu.inc`, `settings_video.inc`, `settings_overlay.cpp`. Same rows, same words, same navy / orange / gold plates.

**Sharp at any size.** The menu drew Brawl's bitmap fonts (font_melee's 20x24 cells, font_hira's 32x32) scaled 2-4x in a 1080p-1440p window: the blur. Its text is now TrueType, drawn by ImGui's FreeType at the window's own pixel size: **Barlow Condensed** Black Italic for the title, tabs, buttons and values (brawlonline.net's own headline face, `website/assets/fonts`), SemiBold for row names and the footer, **Noto Sans** (already shipped for the chat) for the explanations and for any letter Barlow lacks (Noto Sans JP after it). The two Barlow files (OFL 1.1, Google Fonts) are in `runtime/assets/brawl_online/`, copied into `Sys/Resources` with the title card's art; a build without them draws with the game's fonts as before. Plate edges grow with the window (they were 3 pixels at any size). The notices, "N shaders compiling" and the FPS box use Noto Sans too (they were ImGui's 13-pixel bitmap font, scaled).

**No overflows.** The layout fits 1000 x 480 units of the window (it was 960 x 470, so at 16:9 the slanted plates and the footer ran off both sides). Row names shrink to the space left of the value column; values to their column; the explanation under the list wraps in two lines and gets smaller rather than losing its end (a third line was dropped); the focus outline follows the plate's slant (it was a blinking rectangle around a slanted plate); the scroll bar no longer touches the rows' arrows. Checked at 800x600, 1280x720 and 2400x1350.

**Taller windows show more rows** (2026-12-12, recomp 76d9e7a). The menu used to be the same 8 rows at any window shape, with empty bands above and below it in a 4:3, 16:10 or otherwise tall window. The list now gains a row for every 40 units of height left over after the 480 the menu needs, up to 16; the banner moves up and the hint and footer move down by half that each, so the menu stays centred (`FitMenuToWindow` in settings_menu.inc). 1277x985 shows 15 rows, 1024x768 14, 1280x720 10 (the 1000-unit width limits the scale at 16:9 too).

**Value kinds.** Each row's value is drawn as what it is: ON / OFF a switch, a slider a track with a knob (brightness, contrast and vibrance fill from the middle), a choice its value between ◀ ▶ arrows, a button (OPEN, a key or button binding) a small plate. The words are the rows' own.

**Sliders with a mouse or keyboard.** A click on a slider's track sets the value there, and it follows the mouse while held; it is saved when let go (before: any click on the row moved it 5% toward the side clicked, and the bar could not be dragged). Enter / A on a slider no longer raises it a step. A click on a choice's ◀ or ▶ steps back or forward; elsewhere on its row it steps forward as before. A held direction (keyboard or controller) repeats, faster after a second (Master volume from 100 to 0 in about two seconds).

**Controllers.**
- **Hold START for a second** opens the menu, outside a fight (a GameCube controller has neither Home nor Back; in a fight the game would stand still while the menu is open, so there it is F10 / Escape / Home as before). The START that opened it is not also a press in it.
- **START closes** it, as it leaves a game's pause (it was A's twin). A chooses, B goes back (d84fe4d's mapping).
- **L / R** (shoulders or triggers past half; a GameCube controller's Z is not R) go through the Graphics / Audio / Controls tabs from anywhere in the menu; the header shows L and R beside the tab's name while a controller was used last.
- **The footer shows the controller's buttons** (A, ◀▶, B, START) or the keyboard's keys (ENTER, ◀▶, ESC, F10), whichever was used last, with the old words: choose, change, back, close.
- Controllers are read while the menu is closed too, so a button already held when it opens is not a press.

New text for Sarah's review: the title card's hint "F10, Home or hold START = options" (was "F10 or Home = options"); the footer's "START close" (was "F10 / Home: close"; F10 and Home still close it).

**Checked** on a local build of `brawlonline/ui-pass` started without the core (`BRAWL_OPTIONS_TAB`, which now also opens on the title screen): Graphics (top and scrolled), Audio, Controls at 1280x720, 800x600 and 2400x1350, captured with PrintWindow; a virtual Xbox 360 pad (ViGEm + vgamepad, focus check bypassed in a throwaway build since the test task cannot take the foreground): START held at the title opened the menu (and the title took the press, as Brawl does), R went to Audio, the d-pad into its rows, START closed it. Not checked: a real GameCube adapter, macOS / Linux builds, the core build in an online game (the menu code is the same; only its tabs differ).

## 18. Cracks in skinned models with in-between frames (bug report #358, 2026-11-26)

LILL#469 (v0.7.1/v0.7.2, Predict at 120/240): "some models (like squirtle) have a tearing issue on the models, as if the polygons has gaps. it also is visible on kirby as well". Reproduced on v0.7.2 with Predict 240: Squirtle's head split in two across his face, the Final Destination edge through his shell, only in the inserted frames (interpolation off had none).

**Cause.** g3d loads at most 10 matrices a draw, so a skinned body is several draws whose seams use the same bones. Aurora's frame interpolation already paired those draws by matrix content, but Predict decided per draw whether to carry the motion forward and glided each draw by the median of its own matrices, so two pieces of one surface were drawn up to most of a frame apart. Interpolate had a smaller form: a draw with an unresolved matrix showed the newest pose while its siblings showed the in-between one.

**Fix** (recomp `brawlonline/bug358` 9109dc5, merged into `brawlonline/windows-build` 235b3f0): draws that share a matrix are one unit; a unit duplicates as a whole, and Predict decides once per unit (pooled hold gates and median step, one glide).

**Checked** with a Squirtle vs Kirby match on Final Destination recorded at 240 pictures a second, counting stage pixels inside Squirtle: v0.7.2 cracked in 100 of 2621 and 32 of 2025 frames, the fix in 0 of 1979 (Predict) and 0 of 1965 (Interpolate). Predict holds ~19% of draws there instead of ~13% (a whole mesh holds when one piece would have). Kirby was not measured on his own. Ships with the next EmissaryRecomp release.

## 19. Direct3D 12 on Windows again (2026-11-26)

Board card: Direct3D 12 on Windows again, through SDL_GPU's D3D12 backend with shaders to DXIL (put off on 2026-11-24). Until 2026-11-19 the recomp drew through Dawn and started on Direct3D 12 first on Windows (v0.6.0 still does). kalomaze's 493d122 / 8d17a3a replaced Dawn with SDL_GPU (most of the 40-51 -> 60 fps win), and the run-time generated GX shaders came out as MSL or SPIR-V only, so Direct3D 12 could not start: the Graphics API row's DIRECT3D 12, and Automatic's first choice, quietly ended on Vulkan. Fixed in recomp `brawlonline/d3d12` 6740e59, merged into `brawlonline/windows-build` c8bb8fe (local, not pushed, staging not rebuilt).

**How.** The SPIR-V glslang already makes goes on through SPIRV-Cross to HLSL (shader model 5.1) and through Windows' own `d3dcompiler_47.dll` to DXBC (aurora `lib/gpu/shader_d3d12.cpp`). A SPIR-V descriptor set is already the register space SDL_GPU's D3D12 root signatures use and a binding the register, and SDL_GPU flips Vulkan's viewport, so the shaders change in nothing else. Nothing is shipped for it (d3dcompiler_47 is part of Windows 10 and 11, Windows on ARM too). DXC (DXIL) is there behind `AURORA_GFX_FLAGS=dxc` with `dxcompiler.dll` + `dxil.dll` beside the program, but not shipped: ~21 MB for compiles only ~20% faster.

**First-use stutter, and the cache.** Compiling HLSL is the cost Vulkan doesn't have. The same 720 GX shaders on one thread: FXC 22.6 ms mean (p90 54, p99 76 ms), DXC 18.0 (p90 32, p99 42). In a match, pipelines built on the workers took 65-67 ms each on Direct3D 12 against 6.6-7.6 ms on Vulkan (whose NVIDIA driver keeps its own cache). So every Direct3D 12 shader is kept in `Cache/shader_cache_d3d12.bin` (keyed by the SPIR-V, the format and a cache version): with it warm, pipelines took 5.9-7.9 ms, Vulkan's time. A PC pays the compile once per shader; "Hide first-time shader hitches" (on by default) skips a draw meanwhile, as on Vulkan. The pipeline cache (configurations) is the same file for both backends.

**Which one starts.** Automatic is now Vulkan, then Direct3D 12 (it was Direct3D 12 first, which never started): Vulkan is what every release since v0.7.0 played on and builds new shaders ~10x faster on a cold cache; Direct3D 12 is the fallback for a PC whose Vulkan can't start (no driver, older Intel graphics, Windows on ARM's), and the Graphics API row (Options > Graphics, "Takes effect after a restart") picks it by hand. Checked with no Vulkan driver (`VK_DRIVER_FILES` at nothing): "Failed to create the SDL_GPU device (vulkan)", then Direct3D 12. On Direct3D 12 the first start's quality preset reads the GPU from DXGI (at most 512 MiB of its own memory = integrated). Whether Automatic should prefer Direct3D 12 on some GPUs (Intel's) is open: no such GPU here to measure.

**Measured** on Sarah's PC (RTX 4070, first-start High preset, other sessions busy): GPU time per 60 Hz frame (Windows' per-process 3D engine use, two runs each) Vulkan 1.44 / 1.55 ms, Direct3D 12 1.71 / 1.64 ms. **Crossplay** with the recomp on Direct3D 12 (unranked; Direct sets through bad_wifi with 26-206 rollbacks a game and on random stages; room sets against Dolphin and recomp against recomp; cold and warm cache; DXC): 24 games, 69,610 checksums, 0 mismatches. Battlefield and Smashville screenshots match Vulkan's. Nothing a backend draws reaches the game's state here. Not checked: an Intel or AMD GPU, Windows on ARM, the merged `windows-build` (the merge was clean against three unrelated commits), a release build.

## 20. A lost graphics device (bug report #365, 2026-11-26)

Recomp `brawlonline/device-lost` a2613b4, merged into `brawlonline/windows-build` 556fea3 (local, not pushed, staging not rebuilt); launcher message in main.

**What it is.** The driver takes the device away: a reset after the GPU stopped answering (Windows' TDR), a fault on the GPU (a read or write where nothing is mapped), or a crash in the driver or in an overlay hooked into it. Every object made on it is gone, and Vulkan does not give it back. Until now the game closed itself (recomp f5a9ef3: left alone, failed submits piled up at ~2.5 GB/s until the driver crashed it), with exit code 0, so the launcher said nothing and players saw the game close "randomly". Every device-lost report so far was NVIDIA on Vulkan (#354 RTX 3060, a GTX 1650, #364 GTX 1070 Ti, #365 RTX 4090 twice, each ~0.2 s after the match barrier, in a just-loaded stage's first frames).

**Now it is made again.** None of the game's state is on the GPU: aurora makes its textures, buffers and pipelines from guest memory and the pipeline cache. So at the next frame the game thread (aurora.cpp `recover_lost_device`, at `begin_frame` after the GX thread's sync) stops the frame worker and the presenter, lets ImGui's objects, gfx and the device go, and makes them again as the start does; the GX state the game set stays (its loaded texture and TLUT objects among it) and the frames in flight are dropped. Measured: ~0.3 s on Vulkan, ~0.6 s onto a cold Direct3D 12; the next frames present at 60/s.
- **Retry limit.** 3 new devices a run; the 4th loss closes the game with **exit code 0x4c**, which the launcher shows as "EmissaryRecomp closed because the graphics driver kept resetting. Updating the graphics driver, or closing overlays and capture programs (OBS, Overwolf, RivaTuner, Medal), can help." (new string, for review).
- **Direct3D 12.** On Windows the second loss on Vulkan moves to Direct3D 12 (Direct3D checks every buffer read), and Automatic picks Direct3D 12 first on that PC from then on (`UserData/automatic-graphics-api.txt`; a Graphics API chosen by hand is left alone). A new device that can't be made on one API tries the other.
- **On screen.** The Brawl Online UI shows "Graphics driver reset: recovered" or "Graphics driver reset: now on Direct3D 12" for 10 s (new strings, for review).
- **What could be lost with it.** Images the game draws only once: Brawl renders the name tags over the fighters once at HUD load into an EFB copy that only the GPU had, so they came back as grey boxes. One-shot color copies are now also read back into guest RAM asynchronously, as a console's copy is (aurora efb_ram `keep`: up to 256 KB, 64 destinations, once in 30 frames per destination; `AURORA_KEEP_COPIES=0` off); a new device decodes them from there.
- Objects carry their device's generation, so one of an old device still held somewhere is never released on the new one; ImGui images handed out by `aurora_imgui_add_texture` keep their pixels and get IDs of aurora's own, swapped for the current texture each frame.

**Why it is lost: logged now.** At each loss (and once at the start) the recomp's console.log has the driver version, the driver's own fault report where the device has `VK_EXT_device_fault` (its description, the faulting addresses and kinds, the vendor's codes; NVIDIA 610 has it), and the other programs' DLLs in the game. #365's game had six: Overwolf's Vulkan hook, RivaTuner's Vulkan layer, Medal's Vulkan hook, OBS's hook, TikTok LIVE Studio's detour and Overwolf's OBS hook (#343, IGGY: OBS and TikTok LIVE Studio). Sarah's own PC has OBS, Overwolf and RivaTuner's in the game too, and its driver has reset under the recomp (nvlddmkm 153). Hooks around Vulkan's present are a known cause of lost devices on NVIDIA; the next reports will say whether every loss has them.

**Bounds checking.** SDL left Vulkan's `robustBufferAccess` off; it is on now wherever the device has it (an SDL patch), so a shader's read past a bound buffer (aurora pulls vertices out of storage buffers by the game's indices) reads zeros instead of faulting the GPU, as on Direct3D 11 and 12 (Dolphin's D3D11 on the same NVIDIA cards loses no device). Cost on an RTX 4070, replay 004 at 4.5x and MSAA 4x (#365's settings), the process's 3D engine use, 3 runs each alternated: **4.36 ms of GPU a frame with it, 4.30 without** (+0.05 ms, inside the runs' own spread of 4.24-4.38); memory the same. `AURORA_GFX_FLAGS=norobust` turns it off.

**Checked** (corpus replay 004 through the core's playback, every frame's gameplay checksum against the file's; `AURORA_TEST_DEVICE_LOST_AFTER_SUBMITS=N`, now on each of the first `AURORA_TEST_DEVICE_LOST_TIMES` devices): one loss mid-match: 6,558 of 6,558 frames in sync, screenshots with the picture, the notice and the name tags back; two losses, the second onto Direct3D 12: in sync, the file written, the next start on Direct3D 12 first; four losses: Vulkan, Direct3D 12, Direct3D 12, then the close with exit code 0x4c. **Not checked:** a real driver reset or GPU fault (so not what the fault report says), a live online session through a loss (to the session the pause is a hitch like a settings change's), AMD or Intel GPUs, the Linux and macOS builds.

## 21. A lost device on Direct3D 12 (bug report #369, 2026-11-27)

Recomp db94c4b on `brawlonline/windows-build` (local, not pushed, not released).

**The report.** "The game kicks me out of ranked, with error code 0x1": an RTX 3060 Ti (driver 560.94) whose driver reset three times in 7 minutes (nvlddmkm 153 in the same seconds as each exit). Section 20's recovery took the first reset, on Vulkan, onto Direct3D 12, and Automatic picked Direct3D 12 first from then on. Each later reset, now on Direct3D 12, crashed with exit code 1 inside SDL3.dll, on the frame worker: `D3D12_PushVertexUniformData` (read 0x8) or `D3D12_INTERNAL_BindGraphicsResources` (read 0x0).

**Why.** SDL's D3D12 backend maps a uniform buffer each time a command buffer takes one. On a removed device that Map fails, the acquire returns NULL, and the push and the bind read through it. A failed `Present` set no error either, so aurora logged "Failed to submit a command buffer: " with no text and never saw the loss.

**Fixed (SDL patches in AuroraSDL3Patches.cmake):**
- With no uniform buffer, a push or a bind does nothing (the device's commands are thrown away anyway).
- A failed `Present` sets its error, and any error whose HRESULT is a removal (DEVICE_REMOVED, HUNG, RESET, DRIVER_INTERNAL_ERROR) ends in `[DXGI_ERROR_DEVICE_REMOVED]`, which aurora's `names_lost_device` looks for. SDL swaps the code for the removal reason, and that reason's system text doesn't say the device is gone.
- `D3D12_Submit` no longer returns holding `submitLock` when a command list fails to close.
- aurora's `write_buffer`/`write_texture` no longer copy into a failed map.

**Test hook.** `WIICOMPILED_TEST_D3D12_REMOVE_DEVICE_AFTER_SUBMITS=N` calls `ID3D12Device5::RemoveDevice` at the Nth submit. That is a real removal, for this process only (no TDR).

**Checked** on an RTX 4070: the v0.7.4 release with only SDL3.dll swapped, corpus replay 004 on Direct3D 12, the device removed mid-match.
- SDL with only the hook crashes exactly as the report does (empty submit error, then 0xc0000005 read 0x8 in `D3D12_PushVertexUniformData`, exit code 1).
- With the fixes, a new device comes in ~0.5 s. Two runs rebuilt onto Direct3D 12 and one onto Vulkan: while the removed device is still alive, D3D12 says "unsupported", because a process gets one device per adapter, and the other API took over.
- Two of the three played 6,558 of 6,558 frames in sync. In the first run the playback stood still at frame 3170 after the rebuild (the game thread waiting at the playback's loop top, not in the GPU). It didn't happen again, and a run without removal passed.

**Not checked:** a real driver reset on Direct3D 12, and a live online session through one.

## 22. Why the device was lost: a fence released while still pending (2026-11-27)

Recomp `brawlonline/fence-release` 2673c81, merged into `brawlonline/windows-build` de119c8 (local, not pushed, not released).

**The pattern in the reports.** Every recomp bug zip from #343 to #370 was checked (survey: device, driver, API, settings, scene at the loss). There were 7 losses on 5 PCs (RTX 3060, GTX 1070 Ti, RTX 4090, RTX 3060 Ti on Vulkan and then on Direct3D 12, Intel Iris Xe), plus a GTX 1650 from an earlier board card.
- All of them were in a match (`scMelee`), most a few seconds after the stage loaded, online.
- Each came after seconds of swapchain acquires waiting 12-64 ms frame after frame (the GPU falling behind), even on the 4090.
- All were on v0.7.1 or later. v0.7.0's zips (9 runs on an RTX 3080, an RTX 5070, an RX 9070 GRE) had none.

**The bug.** `gpu::retire_finished_work_without_present` (recomp 26f3108, the minimized-window leak fix, first in v0.7.1) runs after every encoded frame. On a frame that asked for no swapchain image, it submits an empty command buffer with a fence. On the next frame, if the presenter had asked for an image in between, it released that fence without looking at it. With `SDL_SubmitGPUCommandBufferAndAcquireFence` the caller holds the fence's only reference. So a fence released before the GPU reached it went straight back to SDL's pool, and the next submit took it and reset it while it was still pending (`VUID-vkResetFences-pFences-01123`). SDL's Direct3D 12 backend reuses a pooled fence the same way: it signals it back to unsignaled from the CPU.
- From then on, the newer submit counted as finished when the older one signaled. SDL handed its uniform and transfer buffers to other work, and destroyed objects it held, while the GPU still used them.
- Frames that ask for no image are a rollback's re-run frames (never presented), and the frames the presenter drops when frame interpolation runs ahead of a GPU that is behind. So the bug fired all the time exactly when the GPU was several frames behind: the start of an online match, and the main menu on a slow GPU with interpolation on.

**Fixed:** the fence is released only once `SDL_QueryGPUFence` says it has signaled; until then the next call checks it again (or waits for it, as before, on a frame with no present). The minimized window (no presents at all) is unchanged.

**How it was found and checked** (RTX 4070, driver 610.88; scripts kept locally in tmp/gpuhang, not committed):
- Khronos validation layer (the GitHub nightly's `VkLayer_khronos_validation.dll`, through `VK_ADD_LAYER_PATH`, `VK_INSTANCE_LAYERS` and a `vk_layer_settings.txt`; `VK_LOADER_LAYERS_DISABLE=~implicit~` keeps OBS, Overwolf, RivaTuner and Steam's layers out). The harness passes those to recomp instances through `PPHARNESS_RECOMP_ENV`, and video settings through `PPHARNESS_RECOMP_TOML`.
- Replay 004 through the core's playback with synchronization, thread-safety and GPU-assisted validation: clean, apart from one spec note (SPIR-V 1.3 shaders on the Vulkan 1.0 device SDL makes). Playback has no rollbacks and presents every frame.
- `test_direct_set_through_netsim` (two recomps, bad Wi-Fi: rollbacks all the time) at 2.25x MSAA 4x under synchronization validation: v0.7.4 had 27 and 52 `VUID-vkResetFences-pFences-01123` errors, all in the matches. The fix had 0 and 0.
- The same set at 4.5x MSAA 4x with 120 fps interpolation and no validation, which is about #365's settings:
  - v0.7.4 lost the device in game 1 in 2 of 2 runs: Windows TDRs (Display 4101, nvlddmkm 153).
  - The same tree as the fix, without it, lost it at the main menu in 1 of 1 runs.
  - The driver's fault report each time: "invalid read at 0x0" or "invalid write at 0x0".
  - With the fix: 2 of 2 runs played all 3 games, with no loss and no driver event.

**Not checked:** Direct3D 12 with the fix under the same load, AMD and Intel GPUs, Linux and macOS.

**Still to look at:** a rollback re-runs every frame on the GPU in full, though only the last one's image is ever shown (the hidden advances in runtime/src/brawl_rollback.cpp). Not drawing the earlier ones would cut the GPU's work in a deep rollback from depth + 1 frames to 2.

## 23. Frame pacing online (2026-11-27)

Recomp `brawlonline/pacing` dc71a16, merged into `brawlonline/windows-build` 4f078da (local, not pushed, not released); the recomp's
own write-up with the measurements is its `docs/frame-pacing.md`.

**The card:** online the recomp reached about 180 of 240 fps and felt laggy and uneven next to Dolphin. Her last online match (v0.7.4, RTX 4070, 240 Hz fixed refresh, Predict 240, ping
~110 ms, delay 1) rolled back on 61% of frames with no late frames: the game kept up, the picture didn't.

**Causes and fixes** (presentation only; no simulation or network change):
- Every frame right after a rollback was shown without inserted frames (Predict's "discontinuous" hold): at a rollback
  every other frame the picture switched between 240 and 60 Hz several times a second. The rollback's re-run frames
  already retire their transforms in Aurora, the last one drawn in full, so Predict now carries the frame after a
  rollback on from the re-run's last frame (`AURORA_PREDICT_ROLLBACK_HOLD=1`: the old way).
- Each frame showed the moment it was ready, so a frame that ran a re-run first came ~3.5-7.5 ms later than one that
  didn't, and its inserted frames moved with it. Ported Dolphin's present hold (PresentStats::PresentHoldUntil: due
  time + 95th percentile of the last 120 frames' lateness without stalls, at most 8 ms; vi.cpp passes the due time from
  `DetClock::TakeFrameDue`). Off on macOS for now (presents there run on the game thread). `AURORA_PRESENT_HOLD=0`.
- No inserted-frame backstop online (the slot controller only ran retrace-paced, which Brawl Online never is), and it
  stepped 240 -> 180 on a 240 Hz fixed screen, which shows pictures for 1, 1 and 2 refreshes. New: a controller fed
  by the presenter (late or dropped inserted frames, a late frame after waiting for the encode), a quarter of a second's
  frames to step down, never below 120 at 240; and on fixed-refresh screens at a multiple of 60 Hz only even steps
  (240 -> 120 -> 60).
- The presenter spaced inserted frames a refresh +3% apart; at 240 on 240 Hz each came later than the last, the third
  ~3.8 ms before the next frame's image. Now exactly a refresh.
- New per-match log line `recomp display:` in dolphin.log (beside `recomp pacing:`): presents, frames shown alone,
  frame-to-frame spacing, holds, late/dropped inserted frames, a modelled screen's shown pictures and uneven share.

**Measured** (two recomps in Direct matches on this PC, 92 ms round trip + Aggressive delay, both players moving; each
match an A/B, old side vs new side): frames shown without inserted frames ~470 -> ~60 a minute, frames over 2 ms off
the 60 Hz beat ~870 -> ~200, uneven motion on a modelled 240 Hz screen ~10.5% -> ~2.5%, the same at 2.25x MSAA 4x. On
the real screen (PresentMon, primary 240 Hz monitor, two pairs): pictures shown 199-205/s -> 222-226/s, uneven
9.9-10.9% -> 2.9-3.4%, screen time in pictures held over 6 ms 25-30% -> 11-13%. The cost is the hold: the frame's
image ~4 ms later on average online with rollbacks (~1 ms without), because ~15% of frames come late and the others
wait for that spread; a lower percentile gave the jitter back (80th: 0.8 ms, but most of the gain lost).

**Not seen yet: a GPU that can't keep up** (two recomps at 2.25x MSAA 4x on one RTX 4070: ~180 pictures a second
shown for both arms, presents on time, the GPU late). The controller would need the GPU's completion times.

**Next, not done:** the shared core's Brawl session lacks MachineSession's rule that holds back remote inputs arriving
in the last 5.5-8 ms before a frame's boundary (they roll back in the next frame's sleep instead of making this frame
late); that tail is what the hold waits for, in Dolphin's Brawl too. And a late frame could be covered by one more
predicted picture of the frame before, instead of every frame waiting for it.

**2026-11-28, the hold at the 99th percentile** (recomp 7affa20 on `brawlonline/windows-build`, local; the card: her
v0.7.6 Unranked match felt good, with a small stutter from time to time).
That match (ping ~65 ms, Aggressive delay 1, 52% of frames rolled back) showed 232 pictures a second, 1.9% uneven, but
~275 rollbacks (~2 a second) started at the frame's boundary: at ~65 ms ping the other player's inputs land in the
pacing wait's last ms. Those frames were ~2-6 ms late, fewer than the 95th percentile's 6 of 120, so the hold skipped
them and each was shown out of step. With the 99th, paired v0.7.6 matches through netsim at 65 ms had less uneven
motion in 8 of 8 pairs (1.2-1.4% vs 1.6-1.8%) for 0.35-0.8 ms more hold. Dolphin's hold stays at the 95th.
`AURORA_PRESENT_HOLD_PERCENTILE=95` is the old rule. The match's two mid-game stalls (frames 49 and 38 ms apart) had no
cause in its logs. The recomp's docs/frame-pacing.md has the details.

## 24. Dolphin HD texture packs (bug report #374, 2026-11-27)

"Hd portraits dont load on emissary" (LUIG#1, v0.7.4). The recomp reads Dolphin-named textures (`tex1_<w>x<h>[_m]_<texture
hash>[_<palette hash>]_<format>`, .png or .dds) from `UserData/texture_replacements`, `UserData/Load/Textures` and
`UserData/mods/*/textures`, once at start (Config.toml `[video] texture_replacements`, on by default;
`texture_dumps = true` writes each unmatched texture to `UserData/Cache/texture_dumps` under the name it needs). The
reporter's pack indexed 4703 files and the CSS's other textures matched; the portraits (128x160 CI8) never did.

A palette texture's name hashes the part of the palette it uses. Aurora took the palette from its own mirror of the TLUT
slots, which follows only GXInitTlutObj -> GXLoadTlut on one host object; Brawl's NW4R code fills the portraits' TLUT
object inline and reuses it, and deferred native draws load a copy, so the mirror had nothing there: palette hash 0, no
match, and no dump either. Recomp `brawlonline/hd-portraits` f331bb6 (merged into `brawlonline/windows-build` af3786f,
local, not pushed, not released) hashes the palette the renderer decodes the texture with. Harness check: Dolphin and
the new build dump the same 18 portrait names, the old build none; a PNG named after Dolphin's dump replaces Mario's
portrait in P1's panel.

Not done: the launcher doesn't share the netplay Dolphin's `Load/Textures` with the recomp (as it shares the NAND save),
so a pack has to be copied into the recomp's `UserData` by hand.

## 25. The sound's output queue keeps a level (bug report #376, 2026-11-27)

"Game audio is choppy in Emissary" (LORD#535, v0.7.4, i7-10700K + RTX 3080, 4.5x, MSAA 4x, anisotropy 16x, Predict
120, Direct3D 12, 1440p exclusive). The AI's blocks reach the SDL stream at the emulated time's pace, a frame's worth
at a time. The stream played them at the device's pace with nothing kept ahead and no control of its level, so each
frame shown late ran the device dry, and the device played hard silence. In the reporter's 19 matches frames came up to
85 ms late (10 s stretches at 58.5 fps, 14-26 re-anchors a match in one session). Their recomp logged at least 10
frames a second more than 20 ms apart (Sarah's 9800X3D: about one every few seconds). The queue's average was anywhere
from 33 to 68 ms (Sarah's PC: 14.5 ms). Bug report #378 adds the other side: after a fall-behind of over 100 ms the
queue sat at its 120 ms cap for the rest of the match, about 100 ms of sound lag.

The heavy video settings are most of the lateness. Paired recomp-vs-recomp Direct matches over long_haul on this PC
(two games on one RTX 4070) went from 5% uneven frames at 1x to 32% at the reporter's settings, with 10 s windows of
up to 156 late frames, and the queue swung from empty to full (19-26 blocks dropped at the cap).

Recomp `brawlonline/audio-buffer` 1085f22 (merged into `brawlonline/windows-build` 7033d5c, local, not pushed, not
released) does what Dolphin's mixer does with its 80 ms AudioBufferSize. The queue starts filled to a target,
`WIICOMPILED_AUDIO_BUFFER_MS`, default 60 (0 = the old queue). The stream's frequency ratio follows the queue's level
averaged over about 0.5 s: faster above the target, slower below, up to 2%. When the device has run dry (its read
callback found the queue more than 2 ms short), the queue is filled back to the target with silence once, so the next
late frame finds sound ahead of it. Blocks drop only above 180 ms. The `recomp audio:` line adds `ran dry N times (X ms
short), refilled X ms, rate [min, max]`.

Paired A/B in one match (one exe, old queue on game-a, new on game-b, 90 s): at 1x the queue average went 26.7 -> 60.5
ms and it ran dry 9 -> 2 times (124 -> 49 ms short). At the reporter's settings, with both games 2.4 s behind real time,
the average went 73.9 -> 61.0 ms (no sitting at the cap) and it ran dry 147 -> 34 times. The silence in total is the
same there: a game that falls behind real time has that much less sound to play. The silence now comes in fewer,
longer gaps.

Not done: Dolphin fills a gap with its last granules (crossfaded) instead of silence; the recomp still plays silence
when the game itself is too slow.

### 25.1 The pitch stays put (bug report #390, 2026-11-28)

DODO#581 (v0.7.6, RTX 4070 Ti SUPER, exclusive fullscreen 1440p, 3x, MSAA 4x, Predict 120): "Opening and closing the
window seems to change the audio pitch at random. Progressing into a match ... doesn't seem to have this issue." The 2%
rate above was the pitch: a frame 60-100 ms late (the menus have several, scene loads, a window or display mode change)
ran the device dry, the refill put the queue back at its 60 ms target at once, and the frames after it, which DetClock
runs back to back until the timeline has made up the lag (up to its 100 ms kMaxLag), added the same time again. The
queue sat 60-100 ms over the target and the rate went to +2%, a third of a semitone sharp, for 4-5 s (a simulation of
the queue, E:\brawl-online-testing\bug390\sim.py). In a match such frames are rarer, and the ones over 100 ms re-anchor
the timeline instead of catching up.

Recomp `brawlonline/bug390` 67f0d09 (fast-forwarded `brawlonline/windows-build`, local, not pushed, not released) keeps
the pitch as Dolphin's mixer does: the refill waits 50 ms for the game to make up the time and fills only if the queue
is still under half its target (a re-anchored stall); a queue more than 50 ms over its target drops the blocks coming
in until it is back at it (one skip, logged `[audio] output queue over its target ... skipped N ms of sound to it`,
the first 50 times); the rate only takes up clock drift and a dry run's few ms, up to 0.5%. The `recomp audio:` line
adds `trimmed N times (X ms)`. Game-thread stalls injected on the CSS (SuspendThread on the guest's main thread, 80,
95 and 150 ms, harness/tests/test_scratch_bug390.py `test_bug390_audio`, WIICOMPILED_AUDIO_DUMP against
WIICOMPILED_AUDIO_DUMP_OUTPUT): no skip and no silence put in after the 80-95 ms ones, except one whose catch-up
frames were slow too (a 69 ms skip), a 50-60 ms fill after the 150 ms ones, nothing in the match after them. With the
refill still at once, every 80 ms stall had cost a fill and a 72-84 ms skip.

The same report's other half, the SSS icons' shadows that "randomly break ... twitch around" on the latest driver for
a 4070 Ti SUPER, did not show here (RTX 4070, v0.7.6, the reporter's video settings on D3D12, windowed): 2,176 frames
of the SSS recorded at 240 (Predict's inserted frames included) while the cursor swept the icons had no draw out of
place.

### 25.2 The gaps' edges fade (bug report #395, 2026-11-29)

LORD#535 again (#376's reporter, now on v0.7.6, same settings): "Audio still choppy. Definitely smoother than before
still has cracks and pops at random times." The zip's 22 online matches show both halves. First, v0.7.6 has #376's
level control but not §25.1: every match's rate went the whole [0.980, 1.020], and every dry run, most only a few ms
short (5 dry runs, 18.2 ms short in all), was followed by 60 ms of silence put in at once (refilled 298.9 ms). 67f0d09
already takes that silence out. Second, the dry runs themselves stay. Frames came up to 50-98 ms apart in each match
(15-19% uneven at 120 Hz, his 4.5x/MSAA 4x), so the device still found the 60 ms queue short 1-8 times a match. Each
gap went straight from the waveform to 0 and back, and a step like that is a click however short the gap. A trim's
skip was a step too.

Recomp `brawlonline/bug395` 16e69bd (fast-forwarded `brawlonline/windows-build`, local, not pushed, not released) fades
the edges, as Dolphin's mixer holds its last sample through a gap instead of dropping to 0. When the device's read
finds the queue short by 8 frames or more, the read callback puts a 3 ms fade from the last frame queued down to 0 into
the stream. A refill's silence starts with the same fade. The block after a gap, or after dropped blocks (a trim or a
full queue), fades from where the queue's sound stands to its own over 3 ms. The edge state is read and written only
under the SDL stream's lock, which SDL holds around the callback and the game thread takes with SDL_LockAudioStream.
`WIICOMPILED_AUDIO_EDGE_MS` sets the fade length (default 3, 0 = off), and the `recomp audio:` line ends with `faded N
gap edges`.

Test: `test_bug390_audio` with 12 game-thread stalls (70/80/95/150 ms) and `SDL_AUDIO_DRIVER=disk` writing what the
device played (nothing is heard; `SDL_AUDIO_DEVICE_SAMPLE_FRAMES=320`, `audio.muted=false`). With the edges off, 20 of
23 gaps next to sound stepped by thousands (s16, up to ~10,000) at an edge. With them on, 0 of 19 did. The queue's
output had fades only at the 12 stalls, none in the quiet CSS before them or the 30 s match after. Kit:
C:\Users\sarah\bug395 (h.ps1, edges.py).

Left as it was: the gap itself, when the game's frames are more than 60 ms late (the heavy video settings), and the
waveform jumps at rollbacks, which Dolphin has too.

## 26. The older CPUs' engine, a download of its own (2026-11-27)

The card: shipping both Windows engine DLLs costs about 230 MB more install. The Windows release held both engines: `engine_usa.dll` (x86-64-v3) and `engine_usa_v2.dll` (x86-64-v2, for
processors without AVX2/FMA), about 245 MB each (84 MB compressed). Only about 1% of players need the second (1 of
about 160 x86 CPUs in the bug-report logs, an i7-4930K, plus bug #189's Phenom II). Shipping only v2 to everyone was
measured at +4% game-thread CPU a frame (v0.7.5, 9800X3D, replays 004 and 012, three interleaved rounds: 4.60 -> 4.77
and 4.93 -> 5.14 ms; v2 has no FMA instruction, every fused multiply-add goes through `fmaf`); one DLL holding both
would be as big as two.

So releases since recomp 77e041c (branch `brawlonline/oldcpu-split`) split it:

- `EmissaryRecomp-<tag>-Windows.zip` without `engine_usa_v2.dll` (88.6 MB instead of 172 MB from v0.7.5's files), and
  `EmissaryRecomp-<tag>-Windows-OldCPU.zip` with only `EmissaryRecomp/engine_usa_v2.dll` (83.6 MB), in manifest.json
  as `platforms."windows-oldcpu"`. Its name doesn't end in `-Windows.zip`, which the launcher and mm match.
- `WiiCompiled.exe --engine` prints the engine the loader starts on this computer and exits without loading it. The
  loader decides with the engines' own check of the processor (the recomp's `include/host_isa_features.h`, shared by
  `host_cpu_baseline.cpp` and `engine_loader.cpp`), so its answer is always an engine that accepts the processor.
  Started without the engine it needs, the loader says which file is missing and where it comes from.

The launcher (`emissary.rs`, `missing_engine`) never writes down which engine a computer needs: it asks the loader
before every start (once per launcher session), and gets the file when the answer names one the version's folder
lacks.

| When | What happens |
|---|---|
| Install / update | After unpacking, before the version becomes the one that plays: the loader names `engine_usa_v2.dll` -> the OldCPU zip is downloaded (size and sha256 checked) into the unfinished folder. Staged updates the same. |
| Play | The loader names a file the folder lacks -> `engine_usa_v2.dll` is downloaded with Play's progress (like an update), then the game starts; when it can't be, Dolphin plays (`updateFailed`) and the next Play tries again. A missing `engine_usa.dll` installs the version again. |
| Replay / spectate | Never waits for a download: Dolphin plays it this time, the engine is downloaded meanwhile, and the replay program's hard links are made again once it is there (the link marker lists the engines). |
| Moved to an older computer | The next Play downloads it (84 MB). Moved to a newer one: the leftover v2 engine is unused and goes with the next update. |
| No answer from the loader | `engine_usa_v2.dll` is downloaded when missing: a needless download never stops a start, a missing engine would. |
| Releases before the split | Their loader doesn't answer `--engine` (it would start the game), so it is never asked: the launcher reads the program for the text `--engine` first. Their download has both engines anyway. |

The OldCPU zip of a version other than the latest comes from that version's own release (`/releases/tags/<tag>`).

Order: the launcher with this goes out before the first split recomp release. An older launcher installs only the
main download, so on an older CPU it would get the loader's "engine_usa_v2.dll is missing" message until it updates.

Checked: the launcher's emissary tests (50, 11 new: a newer CPU never downloads it; an older one gets it with the install; a moved
install gets it before Play; Dolphin plays when it can't be downloaded and the next Play gets it; no answer; an old
loader is never asked; the installed version's own release; replays; a missing main engine; a damaged download; the
asset parse), with the engine check disabled 8 of them fail. Against the real files: the two zips packaged by
release.py from v0.7.5's binaries with the new loader, served as a local release feed, the real `--engine`: installed
without v2 on this PC, then with `BRAWL_ENGINE_V2` (a new session, as on an older CPU) a replay fell back to Dolphin, the
245,735,176-byte engine was downloaded meanwhile, Play then started v0.7.5 and the replay program had it linked.

## 27. Chat typed quickly froze the game (bug report #388, 2026-11-28)

BLUE#727 on v0.7.6, Windows 11 26300: "if i type too quickly in emissary after a match is over, it just crashes". It
was a hang (launcher: `EmissaryRecomp exit code: cfffffff`, twice), and both hang-watch minidumps (§12) hold the same
three threads:

- the game's thread, which owns the window: `GXDrawDone` -> `aurora::gx::worker::sync`, waiting for the GX thread;
- the GX thread: `wait_for_frame_worker_sealed`, waiting for the frame worker;
- the frame worker: `seal_frame_locked` -> `imgui::render_frame_data` -> `ImGui::Render` -> `EndFrame` ->
  `ImGui_ImplSDL3_PlatformSetImeData` -> SDL -> imm32 -> a message sent to the window, which only the game's thread
  takes.

ImGui tells the platform where a text box's caret is whenever it moves, so every keystroke in the chat box was a new
chance. Fixed in recomp 09f96e3 (aurora `imgui.cpp`/`window.cpp`): the frame worker only notes what ImGui asked for,
and the window's thread hands it to SDL in its event pump (`imgui::apply_platform_ime`, before SDL pumps, so keys
already queued are read with text input on). #382 (a CSS chat hang on v0.7.5, also Windows 11 26300, before the hang
watch) fits the same cause.

It did not reproduce on Windows 11 22631 even on v0.7.6 (harness scratch test `test_scratch_bug388.py`: a Direct set
against a Dolphin, then 30 chat lines typed into the recomp at a key every 5 ms). After the fix the same test (28
lines, spaced under mm's 5 lines in 5 s) has every line arrive and the window always responding. Reading a hang dump
without cdb: walk each thread's stack memory for return addresses in engine_usa.dll's `.text` and name them with
`llvm-nm` (the release keeps its COFF symbols).

## 28. A draw without a position, and a pipeline cache that kept it (bug report #392, 2026-11-28)

EVIL#996 on v0.7.6, AMD RX 6900 XT on Vulkan: "joined a lobby and now game wont launch but only with the dolphin
version". The recomp died in a room's third game (pp-mm: room MNDS, three games started within 22 s, then the
connection closed), and from then on every start (nine in a row, launcher `EmissaryRecomp exit code: 1, signal: null`)
quit about 0.3 s after the core logged `Rooms: online`, before the game's own boot; Dolphin played on. Each run's
console.log ended in the same line, `[aurora] [4] [aurora::gfx::gx] unmapped vtx attr 9`, while the boot prewarm was
still building cached pipelines.

Level 4 is `LOG_FATAL`: aurora's vertex shader generator (`vtx_attr`) had a default for every missing vertex attribute
but the position (attribute 9, `GX_VA_POS`), and the fatal error aborts (the abort handler exits with 1; its own
`[runtime] FATAL` line goes into the transcript's pipe and is lost when the process ends at once). The pipeline cache
wrote a configuration's record when it was queued, before its build, so the configuration whose build killed the game
in the room was rebuilt by every later boot's prewarm. Dolphin goes on through such a draw (its vertex loader reads
the position from whatever bytes come next). Why the game drew without a position in that room is not known.

Fixed in recomp 1cae0d0 (aurora `gx/shader.cpp`, `gfx/pipeline_cache.cpp`): a missing position is every vertex at the
origin (the draw covers nothing), and a queued pipeline's record goes to the cache file only once the pipeline has been
built, so a configuration that ends the program in its build (this, or a driver crash) is not replayed at each boot.
The reporter's install heals with the next release: the bad record then builds.

Reproduced from a copy of a real v0.7.6 `pipeline_cache.bin` with one GX record's position `attrType` (config byte 88)
set to `GX_NONE` and its xxh3 content hash (seed = shader type) recomputed: v0.7.6 logs the same line and exits 1, the
fixed build prewarms all 2339 pipelines and runs.

## 29. PokeFloats' balloons drawn without their shading (2026-12-01)

The card for bug report #411: PokeFloats' balloons were drawn fullbright, without their shading. Next to
Dolphin at the same moment of the same match (Lucario against a CPU R.O.B., P+'s PokeFloats, stage kind 0x50), Onix's
rocks and Squirtle's sides had one color per material in the recomp, at the brightness of Dolphin's lit faces, and none
of Dolphin's darker faces.

P+'s balloons, ported from Melee, light themselves through a ramp texture: a texgen `GX_TG_SRTG` from `GX_TG_COLOR0` (s
= red, t = green of the color channel) looks the shading up, and no TEV stage reads the channel's color itself. On GX
that texgen source is the color channel's lit output (XF lighting runs before texgen). Aurora's vertex shader took the
vertex color attribute instead, and the balloons' vertex color is one gray (0x808080): every vertex looked up the same
texel. The channel's lighting was not even in the shader, since only a TEV stage that rasterizes a channel marked it
used.

Fixed in recomp windows-build (aurora `gx/shader_info.cpp`, `gx/shader.cpp`): a sampled texgen from `GX_TG_COLOR0`/`1`
marks that color channel used (its lighting and uniforms go into the shader), and the texgen reads `vout.cc<N>`, the
lit channel. Checked with a v0.7.8 build with only the two files changed: Onix's faces then span the same range as
Dolphin's (5-95% brightness 99-195 against Dolphin's 100-178 in the same picture area). Found with a local debug build whose
`AURORA_DRAW_DUMP` lines also held each draw's channel state and shader hash (with `AURORA_SHADER_DUMP`), then a shader that paints
lit channels green and unlit ones red: the balloons kept their colors, so their color came from a texture, not a
rasterized channel.

## 30. Vulkan's swapchain refused, and the start never reached Direct3D 12 (bug report #425, 2026-12-02)

Bug report #425 (SAIK#151, v0.7.8, RTX 5070 Ti, driver 617.14, Windows 10): "EmissaryRecomp crashing", exit 0xc0000409
at every start, the console's last line the Vulkan loader's "vkCreateSwapchainKHR Terminator: device handle. This is
likely the result of a layer wrapping device handles and failing to unwrap them in all functions." Its game had seven
overlay DLLs in it, Vulkan layers among them: RivaTuner (`RTSSVkLayer64.dll`), Overwolf (`ow-graphics-vulkan.dll`), OBS's
hook and FPS Monitor (`fpsmonvk64.dll`). Sarah's PC runs Vulkan with the same RivaTuner, Overwolf and OBS, so FPS
Monitor's layer is the likeliest one; which one it was is not known.

The first swapchain came back `VK_ERROR_INITIALIZATION_FAILED`, and Automatic should then have tried Direct3D 12. But
`gpu::initialize` makes a device only when there is none, and the start-up loop let the failed Vulkan device live: the
"Direct3D 12" attempt took that same Vulkan device ("Graphics device: ... on vulkan" a second time in the log), claimed
the new window with it, and that second swapchain is where a layer handed the loader a handle it did not know; the
loader aborts there by design.

Fixed in recomp windows-build (aurora `aurora.cpp`): a backend that fails at start-up has its device shut down with its
window; a backend asked for by name that failed is not tried again in the automatic search; and when Automatic's
Vulkan failed and Direct3D 12 started, `UserData/automatic-graphics-api.txt` says `direct3d12` (as after two Vulkan
device losses, section 20), so later starts never reach the failing swapchain. Test hook (`gpu.cpp`):
`AURORA_TEST_VULKAN_SWAPCHAIN_FAILS=1` answers every Vulkan swapchain with that error. With it, the build before the
fix logged the Vulkan device twice and "Graphics initialization failed"; with the fix the second device is Direct3D 12,
the game runs, and the next start logs "Direct3D 12 first". Not checked: the player's own layers.

## 31. A mod's module reached at its home ran the disc's code (bug report #440, 2026-12-02)

BLUE#727 on v0.7.10 with Project+: "nearly every single bit of subspace emissary in emissary except the first ever fight
crashes instantly when loading, that includes the master hand fight after the intro in classic mode, and the boss rush
mode". The log's last fight loaded `sora_enemy.rel` (enemies and bosses) and died at once: 0xc0000005 in host code, guest
`lr` 0x9419EB10, inside `sora_enemy`'s translated home.

The translation holds every module at a home of its own; a mod's module is linked in place by the game's own Link and
runs in the interpreter. `sora_melee` (resident, translated) imports twelve `sora_enemy` functions and calls them at the
home. `RedirectHome` sends calls into a home to the in-place copy, but only when the code section's size was the disc's.
Project+'s `sora_enemy` is the disc's text with six words turned into branches to 0x158 bytes of hooks appended to the
section, so its home calls ran the disc's code at the home, whose bss never saw the module's prolog. Every Subspace
Emissary level after the first fight (no enemies), Classic's Master Hand and Boss Battles load `sora_enemy`. A second
limit: redirect slots (16) were freed only by a link at the home, never under Project+, and the reporter's session had
run out of them by its first Subspace Emissary level.

Fixed in recomp windows-build 473fd47 (`runtime/include/module_function_match.h`, `hle/brawl_modules.cpp`,
`guest_code_patch.cpp`): each home function is looked for in the in-place section by the shape of its first eight words,
which relocation leaves alone wherever either copy was linked (a branch's displacement and other words' low half left
out, a mod's plain branch taken as a hook). The search tries the function's own offset first, then nearby, following the
shift so far and keeping the functions' order. A function that moved runs where it is now. One not found runs the
disc's code at the home, as all did before. Fewer than half found: no redirect. A module linked in place frees the
redirects into the memory it took, and there are 32 slots. Project+'s modules against the disc's:

| module | at their offset | moved | not found |
|---|---|---|---|
| sora_enemy | 1711 | 0 | 0 |
| sora_adv_stage | 709 | 58 | 18 |
| sora_adv_menu_visual | 3 | 18 | 2 |
| ft_koopa | 185 | 293 | 2 |

`sora_adv_menu_visual` had been redirected by size alone, so most of its functions landed in other code.

Checked through the harness with Brawl Online's plugin on the template's Project+ card: Solo > Stadium > Boss Battles,
Link against Ridley. A windows-build from before crashed as the fight started (0xc0000005, guest `lr` 0x9419EB10, the
player's address). With the fix the fight played to the game-over screen. `mkw_module_function_match_tests` covers
relocation, hooks, appended code, and functions rewritten longer, shorter or gone. Not checked: the Subspace Emissary
levels and Classic themselves. Still open: `sora_melee` also has three data references into `sora_adv_stage`'s bss, and
those still read the home's copy.

## 32. No Vulkan and no Direct3D 12 on the PC (bug report #449, 2026-12-02)

A Dell Inspiron N4030 (Core i3 M 380, Intel HD Graphics of 2010, device 0x0046, driver 8.15.10.2900) has Direct3D
10.1 and OpenGL 2.1 only. SDL_GPU, which the recomp draws with, has Vulkan, Direct3D 12 and Metal backends and nothing
older, so both tries failed (`SDL_HINT_GPU_DRIVER vulkan unsupported!`, then the same for direct3d12). The start threw
that as a runtime error: the fatal dialog with the first try's message, a crash log with empty guest registers and a
memory snapshot, exit code 1, and the launcher's "Dolphin exited with error code: 0x1". The player tried five times.

The game still can't run on such a GPU. It now says so: recomp windows-build 588392f exits with code 0x4d
(`aurora_events.h` `kExitNoGraphicsApi`) and logs "no graphics API started on this computer: it needs Vulkan or
Direct3D 12, ...". There is no crash log, and the dialog is only shown when it started without the launcher. The
launcher (`handle_dolphin_exit_code.ts`) turns 0x4d into "EmissaryRecomp can't start on this computer: it needs Vulkan
or Direct3D 12, which the graphics card or its driver doesn't have. Play with Dolphin instead (Settings > Add-ons)."
(Vulkan alone on Linux). That string is new and needs review.

Checked: main.cpp compiled with the build's flags, plus tsc and eslint on the launcher files. Not checked: a built exe
on a GPU without either API, since none is here.

## 33. 180 on a 144 Hz screen fell back to 120 online (bug report #465, 2026-12-03)

SRLO#707 (v0.7.11, GTX 1660 Ti, 2560x1440 at 144 Hz, Exclusive, V-Sync on, Predict at 180): "stuck on 120 fps". In
every online match the console log went `interpolation slots reduced to 1: 15-34/60 frames could not show their
inserted frames on time (... inserted frame late N ...)`, then `restored to 2 after 2-32 clean seconds`, and down again:
66 times in three sessions. The matches' `recomp display:` lines: 118-170 presents a second, 117-138 shown.

V-Sync on is Mailbox, so §14's cap (Fifo and macOS only) doesn't apply and 180 on 144 Hz sends three pictures a game
frame, 5.6 ms apart, faster than the 6.9 ms refresh (`PresentationJob::spaced` false). In exclusive fullscreen such a
present can wait in its swapchain acquire for the next refresh (the image a newer present replaced comes back then),
and the online slot controller (§23) counted every inserted frame presented over 2 ms past its time as a miss. At one
inserted frame (120) the slots are a refresh apart, nothing waited, the controller restored two, and so on.

Recomp windows-build d4148d3: an inserted frame of a frame whose slots come faster than the refresh is late only
past its time plus a refresh plus 2 ms; the screen's own pace is not a machine behind. A GPU that can't keep up holds
the acquire longer than that and still counts, as do the other reasons (a late frame image after an encode wait,
inserted frames dropped for a newer frame, a full queue). Spaced slots (120 on 144 Hz, 240 on 240 Hz) are unchanged.
`late inserted` in `recomp display:` follows the same rule.

Checked: aurora.cpp compiled with the build's flags. Not checked: a match on a fixed 144 Hz screen in exclusive
fullscreen, which this PC can't do (its screens are G-Sync), so the acquire wait is inferred from the log, not seen.

## 34. A driver reset on Direct3D 12 still crashed, in the descriptor heaps (bug report #467, 2026-12-04)

JSUS#200 (v0.7.11, GTX 1650, driver 610.88, Graphics API set to Direct3D 12): "i had this error in emissary", and
"sometimes i get 'restarting graphic driver'". Their System log has NVIDIA resets (nvlddmkm 153, then Display 4101)
on 11-25, 11-27 (twice), 11-29 and twice on 12-04. The 12-04 03:30 one closed the game with exit code 1. A 158 ms
present came first, then `exception 0xc0000005 ... (read 0x0)` on the frame worker in SDL3.dll's
`D3D12_INTERNAL_BindGraphicsResources`, from `D3D12_DrawPrimitives` in aurora's `gfx::clear::render`. The resets
themselves are the driver's. The crash after one was ours.

**Why.** It's the same family as §21, but a part §21 didn't cover. A command buffer's first bind takes two
shader-visible descriptor heaps from a pool (`D3D12_INTERNAL_SetGPUDescriptorHeaps`). When the pool is empty it
makes a new heap, which happens when more command buffers are in flight than ever before, as after a long present.
On a removed device `CreateDescriptorHeap` fails, the acquire returns NULL, and the bind reads `->handle` through it.
§21's test hook removes the device inside a submit, so aurora sees the loss before it records another draw, and
this path never ran.

**Fixed (SDL patches, recomp windows-build b6dfb47):** a failed heap leaves the command buffer with none. Writing
descriptors then does nothing. The bind returns with its flags still set, and a draw or dispatch without heaps is not
recorded. The failed creation already sets the `[DXGI_ERROR_DEVICE_REMOVED]` error, and the next submit fails, so
§20's recovery makes a new device.

**Found while testing it (aurora imgui.cpp, same commit):** a removal early in the start, while the runtime was adding its
ImGui images, crashed right after "New graphics device on Vulkan ... the game goes on", in
`VULKAN_BindFragmentSamplers` (read 0x28) from `ImGui_ImplSDLGPU3_RenderDrawData`. `add_texture` returned ID 0 when
its texture failed and dropped the entry, the runtime kept that 0 for good, and ImGui drew the image with a NULL
texture on the new device. `add_texture` now keeps the entry (`restore_device_objects` makes its texture on the new
device), and an image draw with ID 0 is skipped.

**Checked** on an RTX 4070 (v0.7.11's SDL patches vs. these, both built alone from SDL 3.4.4 with llvm-mingw; the
Dec 2 dev build's WiiCompiled.exe vs. the same exe relinked with the new imgui.cpp; vanilla disc, Direct3D 12). A
scratch-only SDL hook, not committed, removes the device at the Nth descriptor-heap acquire and skips the pool
once the device is gone. That is the report's order of events.
- v0.7.11's SDL: exit 1, `D3D12_INTERNAL_BindGraphicsResources` read 0x0 (lldb), as in the report.
- New SDL: "New graphics device on D3D12 in 529 ms; the game goes on", still running 40 s later.
- §21's hook at submit 40 (during the start): the old exe crashed in `VULKAN_BindFragmentSamplers` (2 of 2). The
  new one went on to Vulkan and kept running (3 of 3).
- Without any removal, the new exe and SDL run as before.

**Not checked:** a real driver reset, an online match through one, the release build (the exe was relinked from
the dev build with one changed object).

## 35. Spectating rumbled the controllers (2026-12-04)

Spectating a game in the recomp rumbled the controller. Brawl rumbles a controller through the SDK's
`PADControlMotor(chan, command)` (0x802162A4), with the in-game port as the channel. Our P+ plugin replaces that
function (PPOnline `online.cpp`, `hkPadControlMotor`): online only this player's own port rumbles, on the
controller they locked in with, and in a replay or a watched game nothing does. In the recomp, 0x802162A4 is a
native override (`PAD__ControlMotor_HLE`, `hle/input/pad.cpp`). The translator skips that address and a native has
no patch guard, so the plugin's patch never runs. Each hit of a recorded player rumbled the controller in the same
port. Dolphin's playback also drops every motor command itself (`SI_DeviceGCController.cpp`, while it follows a
comm file).

**Fixed (recomp windows-build 7c029a6):** while the core's playback is armed or plays (`Gprb::Session::IsPlayback`:
a replay, a spectated game, a room's game watched), a rumble command becomes a stop. Stops still go out, so a motor
already running stops.

**Checked:** `pad.cpp` and `brawl_online_core.cpp` compile with the build's flags. The exe was not built or run.

**Same cause, the online match (bug report #536, 2026-12-09):** the plugin's other rule (only this player's port,
sent to their controller) did not run in the recomp either. A player whose friend had a second controller plugged
into the player's port number on the friend's recomp felt nothing, but that controller rumbled whenever the player
was hit; a recomp player at P2 on controller port 1 got P1's rumble and none of their own (the 2026-10-20 report
`test_online_rumble.py` covers in Dolphin).

**Fixed (recomp windows-build 99fc357, core `Gprb::SetMotorRoute`):** the core keeps the rule's route. A network
session's start sets it (in-game port `local_slot` to the controller `local_pad`); after the session's end it holds
until the match scene ends, as the plugin's does from `tickMatch` until `offMatch`. `PAD__ControlMotor_HLE` asks
`Gprb::MotorPadOf(chan)` (over the bridge's `CoreMotorPad`): outside a match the port itself, in one the player's
own controller for their own port and nothing for any other (a Wii Remote player's GameCube ports rumble nothing;
`WPADControlMotor` is a native no-op here anyway). When the route changes, all four motors stop first, as the
plugin's `setRumblePorts` does. Dolphin does not use the route: the plugin already maps its commands, and mapping
them twice would drop the player's own.

**Checked:** the changed core and runtime files compile with the build's flags. The exe was not built or run, and
nothing measured a motor in the recomp (its harness has no `rumble_status`).

## 36. First time settings (2026-12-04)

The first start asks for the basic settings (frame rate, resolution, display mode) in a box titled "First time
settings" with OK; closing it in any way saves them, the Emissary title card waits while it is up, and it shows once
for every player, existing ones included.

**Built (recomp windows-build 4a08f0f):** a box over the Emissary title card (`settings_menu.inc`
`DrawFirstTimeSettings`, drawn from `settings_overlay.cpp` `Draw` after the card) with the Graphics tab's own
Display, Resolution and Frame rate rows. Each row applies and saves as it is changed, as in the options menu, and
the box shows the focused row's hint, "Press ESC to edit these settings later." and OK. OK, Escape, B or START
closes it and writes `[video] first_time_settings_shown = true` to Config.toml (the launcher keeps that file across
versions and passes unknown keys through). The card waits for it: `NotifyStrapInputAccepted` holds a lift (boot
shaders ready, a press) until the box closes. The box takes a controller, the keyboard and the mouse like the
options menu; F10 does not open the menu over it.

Never shown for the playback program (`BRAWL_ONLINE_REPLAY_COMM`: replays and spectating copy Play's Config.toml
each time and keep no change), under the harness (`BRAWL_ONLINE_HARNESS_PORT`) or in scripted runs
(`BRAWL_PAD_SCRIPT`, `NSMBW_INPUT_SCRIPT`, `BRAWL_OPTIONS_TAB`, `BRAWL_VIDEO_SWEEP`, `BRAWL_TITLE_HOLD`).
`BRAWL_FIRST_TIME_SETTINGS=1` shows it anyway (screenshots), `=0` never. Core build only.

**Checked:** built in a private build directory and run windowed. The box showed on the first start; Down then Right
set 3x (1440p) and saved it; Enter on OK and, in another start, Escape closed it and wrote the key; the game went on
past the card; the next start had no box. Keys were posted to the window after a posted WM_ACTIVATE/WM_SETFOCUS
(without them SDL drops keys for an unfocused window). Screenshots: `run/artifacts/emissary-first-time/`.

Display uses the menu's own values WINDOW / BORDERLESS / FULLSCREEN (FULLSCREEN is exclusive).

## 37. A Linux processor without AVX2 (bug report #489, 2026-12-05)

HELL#862 (launcher 0.2.33, v0.7.12, Linux 7.0, Xeon X5675, GTX 1660 SUPER): "emissary recomp crashes on start up for
me using vulkan. i dont have D3D12 in backend settings". Every start ended with exit code 1 about 0.1 s after it
began, and so did `--probe-disc`. There was no console.log, and the kept `emissary-<time>.log` files were Dolphin's
earlier log (the core never started). The X5675 is a Westmere (2010): x86-64-v2, no AVX. The Linux release has one
build, for x86-64-v3, and its `host_cpu_baseline.cpp` writes "This build needs a processor that supports AVX2 ..." to
stderr and `_exit(1)`s before anything else runs. The launcher starts the recomp with no pipes, so the player only saw
"Dolphin exited with error code: 0x1". Windows has the v2 engine (§26), and an engine that refuses the processor
shows that message in a box of its own. The graphics API had nothing to do with it.

The launcher now reads `/proc/cpuinfo`'s flags on x64 Linux (`host_cpu.rs`). It checks the recomp's
`host_isa_features.h` list under the kernel's names (LZCNT is `abm`; OSXSAVE isn't listed, and the kernel drops `avx`
when AVX state is off). With any of them missing, the add-on is `needsNewerCpu`, `supported` is false, and so:
nothing to download, "Play Project+ with" EmissaryRecomp can't be chosen, Play and replays use Dolphin and say why,
and an installed copy can still be removed. main.log says "this computer's processor lacks ..." once a start. The
status line "Can't run on this computer's processor: it needs one with AVX2 (Intel from 2013 on, AMD from 2015 on)."
is new and needs review.

Not done: a Linux x86-64-v2 build. Linux has no loader to pick an engine, so it would need a second program in the
release (or a loader), a CI job and a `linux-oldcpu` asset for the launcher.

Checked: the launcher's emissary tests (`host_cpu`'s with a Westmere Xeon's flags, the report's CPU, and a Haswell's; the add-on with
missing features on Linux). Not checked: a launcher on a Linux PC without AVX2.

## 38. Mods of Project+ in P+'s online flow (2026-11-30)

Cobalt 1.34 and Project+ Ex 1.8 play Unranked, Direct and rooms through P+'s online menus
(`docs/design/pplus-mods.md`), each only against players of the same build, which the online core
names to mm by a key of the build's folder, its codesets and the file Dolphin boots for it
(`core/include/BrawlOnline/Online/GameBuild.h`). The recomp runs the same core, so it is one more
engine for them:

- **The build's key.** The recomp boots no launcher file, so the launcher passes the one the
  netplay Dolphin would boot in `BRAWL_ONLINE_BOOT_FILE` (P+'s Netplay Launcher for both mods), and
  the core hashes that (`BrawlOnline::InitCompat`). A recomp and a Dolphin on one build then send one
  key, and mm pairs them. Without the variable the key's boot is `-`, which mm lists for no mod.
- **Its codes.** As for P+, the card's netplay codeset as `UserData/Codes/RSBE01.gct` and `gc.txt`,
  from the mod's folder (`/Cobalt/NETPLAY.GCT`, `emissary/src/launch.rs`), on the same card copy with the
  BrawlEx plugin that Dolphin boots (`<netplay>/pponline-sd-<id>`).
- **Which releases.** A release whose core is from before this sends no `game`, which mm takes as
  Project+, so the launcher starts a mod only in a release whose program reads
  `BRAWL_ONLINE_BOOT_FILE` (`EmissaryFeatures.plusFamily`); otherwise Dolphin plays the mod
  (fallback `noMods`). REX stays on Dolphin (pplus-mods.md §7).
- **The core's checks.** `mbedtls_sha256` for mbed TLS 3 (the recomp's), `_ret` for Dolphin's 2.x,
  as in Spectate.cpp. The plugin keeps at most 32 sections, GameBridge's limit for the module it
  finds the PPOM block in.
- **Checked** (a recomp built from EmissaryRecomp's test-all source with this core and P+'s code
  variants): the recomp on Cobalt resolves `Cobalt:fe22b89a…` (Netplay
  Launcher) or `Cobalt:ee8a6422…` (Offline), the keys games.json lists, and the harness's
  `test_unranked_crossplay` on Cobalt pairs a recomp with a Dolphin and plays the set's game to its
  end with 0 desyncs, against a Dolphin and against another recomp. Build note: a recomp translated from a Rev 2
  disc's `main.dol` never gets past the boot (`DVDCompareDiskID mismatch ... 01 vs 02`: the runtime
  presents the disc as Rev 1); releases are built from Rev 1.

## 39. Project+'s All-Star Versus froze at the stage select (bug report #511, 2026-12-07)

BUHF#681 on v0.7.13: "emissary recomp crashes when booting all-star mode on P+". It is Versus > Special Versus with
OTHER: ALL-STAR (a different fighter per stock): picking the stage froze the game for good (not responding; closed, the
launcher logs exit 0xcfffffff). The reporter's two hang dumps (v0.7.8) and one made in the harness on the v0.7.13
release have the game thread spinning in `func_806DEA48_pp`, Special Versus's sequence loop, its state stuck at 8.
Solo > All-Star is fine.

0x806DEE98, Brawl's Special Versus setup, is a Project+ code variant. P+ hooks it at 0x806DEFD4: under All-Star the
hook saves r2-r31, walks the roster and, for a random slot, calls P+'s fighter pick at 0x805557F0 with
`mflr r27; bl; mtlr r27`. That subroutine keeps its own return address in r8 across its call to `randi`
(`mflr r8 ... bctrl ... mtlr r8 ... blr`) and returns the pick in r18/r19. The translator's check for the
"bl over data, then mflr" idiom (an address fetch in hook bodies) took the unsaved `mflr r8` for that idiom, so the
subroutine became part of the setup's variant and its `blr` the variant's return: the setup returned halfway with the
hook's frame still on the stack and its saved registers never restored, and the sequence loop ran on them.

Fixed in recomp windows-build 2a9dced (`Translator.Core/Disassembly/LinkRegisterScan.cs`, `PpcDisassembler.cs`,
`CodeVariants.cs`): an `mflr rD` whose register goes back into lr (`mtlr rD`) before the code leaves is a subroutine.
The `bl` stays a call, run in the interpreter until its `blr` with a full register sync around it, and the variant is
still translated. With the shipped P+ spec only two variants change: 0x806DEE98 and 0x8077F9C4, the other caller of
the same pick. Checked through the harness on the template's P+ card (netplay codeset): All-Star Versus, Fox against a
random CPU on Final Destination, hung at the stage select on v0.7.13 (twice) and plays on a build with the fix, Fox
losing stocks and coming back. Takes the next EmissaryRecomp release.

## 40. Vulkan's start crashed the game at every start, and Automatic never moved on (bug report #514, 2026-12-07)

Bug report #514 (LUM#129, launcher 0.2.34, v0.7.13, Windows 11 26300, RTX 2070 SUPER driver 617.14), no description:
EmissaryRecomp closed at every start, fourteen times over two hours, exit 1 (once 0xc0000409), while Dolphin played
on its default backend. Reinstalling it twice changed nothing. Its console.log stops at "GPU compatibility vertex
fetch off", the last line before `gpu::initialize` claims the window for the device (Vulkan's swapchain); a healthy
start logs "Swapchain format ..." next. The game's other DLLs there were OBS's hook and HudSight's Vulkan layer
(`hudsightvk64.dll`, a crosshair overlay). Sarah's PC runs Vulkan with OBS's hook, so HudSight's layer is the
likeliest one; which one it was is not known, and the driver is the one in #425 as well.

Section 30's fallback goes to Direct3D 12 only when Vulkan's start fails. Here the start crashed instead, so each
start went the same way. Fixed in recomp windows-build 983ca55 (aurora `aurora.cpp`): before Automatic starts Vulkan it writes
`UserData/vulkan-start.txt` with its process id, and removes it at the first picture shown (or when Vulkan fails the
ordinary way). A start that finds the file, from a process no longer running, logs "Vulkan closed the game before
its first picture last time" and writes `automatic-graphics-api.txt` = `direct3d12`, as in section 30. A process
still running is another window of the game starting at the same moment, not a crash. A start closed by hand before
its first picture also moves that PC to Direct3D 12; that is a working backend, so the cost is small. A backend asked
for by name is not marked.

The crash's own report was lost as well. `FaultReport::Message::Fatal` (runtime `fault_report.h`) wrote to
`GetStdHandle(STD_ERROR_HANDLE)` and terminated the process at once. The transcript's thread had no time to copy the
line from its pipe into console.log, and in a windowed start without stdio that handle is not the transcript's at
all. It now writes to stderr's own C runtime handle and gives the transcript 250 ms first. The "Other programs' DLLs"
line also gives each DLL's load address, so the instruction address in a crash report names the DLL.

Test hook `AURORA_TEST_VULKAN_START_CRASHES=1`: Automatic's Vulkan start writes to address 0, as a crashing layer
would. Checked on a private build (RTX 4070): with the hook, exit 1 and console.log ends with "[runtime] FATAL native
Windows exception ... access: write at 0x0" (before this, no such line); the next start without the hook logs the
line above, then "Graphics device: ... on direct3d12", and the game runs; on a clean folder a start stays on Vulkan
and the file is gone by the first picture. Not checked: the player's own PC or HudSight. Takes the next
EmissaryRecomp release. A player on an older release can't reach the in-game menu's Graphics API, but
`graphics_api = "direct3d12"` under `[video]` in `<netplay>/emissary-recomp/UserData/Config.toml` does the same.

## 41. A paired value lost its second half where it met a scalar: desyncs against Dolphin (bug report #517, 2026-12-08)

Bug report #517 (LIV#184, launcher 0.2.34, v0.7.13, Linux): a desync in a Direct set against a Dolphin player, "the
second time I've had a desync on the recomp and I've never had one on dolphin". Game 9 (Toon Link against Wolf)
desynced at frame 11397 after 3 rollbacks in the whole game, each 1 frame deep. The fighters agreed; the recomp's
mtRand was 6 draws ahead, a fighter effect spawning with random offsets (sora_melee 0x807A3338, six `randf`) on one
machine only. Every earlier desync log with a recomp player has those same 6 draws (#371, #401, #408 twice), and in
the 14 days to 2026-12-08 prod games with a recomp player desynced 0.28-0.47% against 0.09% for Dolphin-only games.
The recomp logs no RNG calls of its own (Dolphin's trace hook is not in it), so its side of each log read "0 calls".

The reporter's replay, played with no rollbacks, splits the same way: Dolphin 0.2.34 differs from the recording at
frame 11397 with the Dolphin player's checksum, and the v0.7.13 release follows the recording. With
`BRAWL_NO_CODE_VARIANTS=1` the release gives Dolphin's checksum; JIT off, the classic interpreter and `G3D_NATIVE=0`
do not. A 4-way bisect with `BRAWL_CODE_VARIANTS_RANGE` over the 297 variants at 0x80700000 and above that ran found
one: 0x80884F00 alone gives the recording, every variant but it gives Dolphin's checksum.

0x80884F00 (sora_melee `fn_27_17A4EC`) holds Project+'s hooks at 0x805595D8 and 0x8057A090. In the second, two paths
meet at 0x8057A204: one loads f2 with `lfs` (a scalar), the other with `psq_l f2,8(r4)` (a pair), and 0x8057A218 is
`ps_mul f1,f1,f2`. The translator keeps each FPR in one of two forms, a scalar (ps0 as a double) or a pair (two
floats), and `ComputePairedFlowStates` is a must-analysis: a register is a pair at a join only if it is one on every
path in. So f2 was a scalar there, the pair's edge narrowed it (`PPC_PsToScalarInline`), and `ps_mul` took
(ps0, ps0) of f2 where Dolphin and the interpreter take (ps0, ps1). The hook stores the second component it computes,
and the game went another way from there.

Fixed in recomp windows-build 9cc7233 (`Translator.Core/CodeGen/CxxLinearCodeGenerator.Locals.cs`): a backward
analysis (`ComputePairDemandIn`) marks the FPRs whose ps1 a paired read (a paired-single helper's operand, `psq_st`
W=0) may use before they are written again; a copy passes the demand to its source, and a guest or indirect call ends
f1's (its return value). `ComputePairedFlowStates` runs its transfer twice, first as a may-analysis (a pair on some
path in), then as the must-analysis the representation follows, which now also keeps a pair where the may-analysis has
one and a paired read follows. The scalar edges into such a join are widened (`PPC_PsFromScalarInline`, ps1 = ps0,
which is what `lfs` and the single-precision ops leave). A join read only as a scalar stays a scalar, so a double
on a scalar path is not rounded to a float.

With the shipped P+ spec, 3 of the 1,170 translated variants change (0x80884F00; 0x801933CC, `ps_merge01`/`ps_sub`/
`ps_sel`; 0x8094E770, a `ps_sub`/`ps_sel` min/max loop on f28-f31 that dropped ps1 at its latch), and 14 of the 120,675
base functions, Brawl's own code: the same min/max loops (0x800A2D38, 0x801127D0, 0x8094E770, 0x8094F0FC), `ps_sum0`,
which reads its third operand's ps1 (0x80094780, 0x80163084, 0x80165768, 0x8016B9F0, 0x8016C870, 0x94529630), and
f12/f28 joins (0x80088FB8, 0x801764BC, 0x80176C6C, 0x801773C4). Every diff was read: each widened value comes from
`lfs`, a copy of one or a single-precision op, and each pair kept is read as a pair after its join.

Checked: the reporter's replay on a build of the fix with the shipped P+ spec and the locked core (0.2.34) gives
Dolphin's checksum at frame 11397 with every variant on. Translator tests: three new in `PairedFlowCodeGenTests`
(a pair kept for a paired read, a join read as a scalar left scalar, no widening of f1 for a read after a guest call);
two tests that asserted the old narrowing now assert the pair; the suite otherwise fails the same 14 as before.
The 50-replay corpus (recorded on Dolphin) on that build: 50 of 50 to their ends, every frame checked, no desync. Not checked: a live match between a recomp and a Dolphin on the fixed build, or that the other desyncs
in prod were this one (their logs have the same 6 draws, but without the recomp's own RNG calls). Takes the next
EmissaryRecomp release.

## 42. Cobalt's character select crashed: a store through a null pointer landed in low memory (board card 1411, 2026-12-09)

Prod launcher 0.2.35, v0.7.14: the game switch from vBrawl V4 into Cobalt X 1.35 crashed as Cobalt's character select
loaded ("tried to execute guest address 0x0", LR 0x801ABFD0 in `fn_801ABE70`, pc 0x8069016C in sora_menu_sel_char,
through `nw4r::g3d::ScnMdl::Pushback` with "MenSelchrBg_TopN"). Not the switch: Cobalt 1.35 booted cold on the same
build crashes at the same place, and so does Cobalt 1.34. Dolphin plays both.

Cobalt patches the CSS's background loop (0x806900D8-0x80690174): the four words that load r22 (`lwz r22,0x234(r26)`)
and use it are NOPs, so the `Pushback` at 0x8069016C takes `*(r22 + 0x10)` with r22 as the function was entered with.
Dolphin's GDB stub stopped there shows r22 = 0x80000000 too, and `*(0x80000010)` = 0, so `fn_801ABE70` sees a null
node and returns. The recomp had 0xC2540000 (-53.0f) at 0x80000008 and 0x80000010 from the first frames of the boot,
and made a virtual call through it.

The writer is Cobalt's netplay codes: the hook at 0x801CAD70 (its body at 0x8056CCD0) loads a Code Menu line pointer
from 0x804E3D80 and does `stb r0,4(r11)`, `psq_st f1,0x8(r11)` and `psq_st f1,0x10(r11)`. The netplay Code Menu
(`pf/menu3/dnet.cmnu`, 0x3D20 bytes at 0x804E0000) ends before 0x804E3D80, so the pointer is 0 (1.35's NETPLAY.GCT
differs from 1.34's only in these pointers, each 0x20 later; 1.34's 0x804E3D60 is past the end as well). Dolphin's
BATs map nothing below 0x80000000 for a Wii title with translation on, so it drops those stores ("Invalid write to
0x00000004, PC = 0x8056cd28" with the MASTER log on). The recomp's lean window masks every address with 0x3FFFFFFF,
so 0x00000008 is 0x80000008's byte.

Fixed in recomp windows-build 16ed9c7 (89ff972, `runtime/src/memory.cpp`): `WriteResolvedFallback` and its
Float32/Float64 forms, where every guest store the lean store policy sends off the inline path ends (translated code,
the interpreter, the JIT's fault-based stores), drop a store below 0x80000000 and log the first 16 ("[memory] a guest
store of N byte(s) to 0x... was dropped"). `RefreshLeanStorePolicy` flags window page 0, so a store through a null
pointer plus less than 4 KiB always gets there; the cached view's stores to 0x80000000-0x80000FFF take the fallback's
fast exit. Limits: a physical-view store to any other page still folds where its cached page is not flagged, and loads
there still read MEM1 (Dolphin reads 0).

The change also drops three stores of the recomp's own, through null bases HLE stubs leave behind: entries 7 and 8
of OSExceptionInit's handler table (0x1C, 0x20, which overwrote the OS globals at 0x8000001C/0x80000020) and the
callback field at 0x8A4 of WPAD's per-channel Bluetooth control block (`WPADInit`'s HLE never makes the blocks; the
readers, 0x80218E24 and 0x80219DB4, are Bluetooth paths the HLE replaces).

Checked on a dev build of the fix (no P+ code variants): Cobalt 1.35's netplay card booted cold reaches its CSS and
stays there with 0x80000008-0x80000017 zero; the harness's `test_unranked_pairs_strangers_on_a_server_stage` with two
recomps, 2 games, 0 checksum mismatches. Not checked: a Cobalt match against a Dolphin, the game switch itself on the
fixed build. Game-switch snapshots of Cobalt made by v0.7.14 carry the -53.0 values; they name v0.7.14 in their
fingerprint, so the next release makes new ones. Takes the next EmissaryRecomp release.

## 43. Not responding for 15 s at a time on a PC short of memory (bug report #530, 2026-12-09)

Prod launcher 0.2.35, v0.7.14, Ryzen 5 5600H laptop with an RTX 3050 Laptop GPU and 7.3 GiB of RAM, Windows 11 26300.
The report came with no words, 26 s after the launcher logged `EmissaryRecomp exit code: cfffffff` (closed while Not
responding). The run's console.log has two `hang watch` stacks of 15 s each: one at the entry of `func_80078648`
during the boot, one in `RuntimeConfigFile::WriteSetting` -> `basic_ofstream` -> `basic_filebuf::open`, called from
the Options menu's Controls rows (`SetControllerButton`) as a button was bound. The same minutes, Dolphin's
Controllers window, started from the recomp, sat 27 s in DWrite at its start, Dolphin's log wrote one line in 757 ms
and could not write game-status.json. The `[dvd] read cache` fill took 23.8 s that run against 2-4 s the day before.

Every dump in the zip (three recomp, two Dolphin) carries Windows' system memory stream (type 21): 0.6-0.9 GiB free of
7.3 GiB, 9-13 GiB committed (limit 17 GiB), 50-160 MiB of file cache. The recomp itself was 1.1 GiB committed in the
boot hang's dump and 1.8 GiB a day before, Dolphin 1.1 GiB, so most of the commit is other programs. The PC was paging:
a page fault on code or on a file's pages waits on the disk, and a thread that takes one in the window's thread stops
the window.

The read cache (dvd.cpp `StartReadCachePreload`, since the fork) loads up to 1 GiB of the disc into private memory at
every start, whatever the PC has free. Recomp windows-build bf9da5c sizes it from `GlobalMemoryStatusEx`: at most
min(1 GiB, free physical memory - 2 GiB), off under 64 MiB (`read cache: off, N MiB of memory free`), and the fill
stops when the free memory falls under 2 GiB plus the next file (`(stopped: memory running short)`). That player's PC
gets no cache; one with 16 GiB and a browser open keeps all of it. The disc is then read as the game asks, as for any
file the cache never held (on an SSD, no measurable change per frame, card 1036).

Not done: the Config.toml write stays on the game's thread (on a PC that pages, anything there can stall);
the launcher does not tell a player that the PC is short of memory. Checked: dvd.cpp compiles with the release's flags;
no recomp build or run of the fix. Takes the next EmissaryRecomp release.

## 44. Cobalt's matches without music (board card 1485, 2026-12-09)

Cobalt X 1.35 on v0.7.15 played no song in any match, offline as online, nor in the waiting room; the menus had
music and the sound effects played. Not the recomp's sound: the song's StrmSound was prepared and never got its
start (`+0x64` stayed 0), because sora_melee's song task waited `0xCCCC` frames (about 14.5 minutes) before
starting it. The wait is `fn_800791F0`'s return value, which Cobalt's codeset makes a read of the u16 0x1024 bytes
below the song manager's song table (Project+ Ex's CustomEnding hook and P+'s My Music both patch that function, and
the hook wins). That memory belongs to another object. On Dolphin it held zeros during a match; on the recomp, whose
MEM2 heap is laid out differently, it held that object's unwritten `0xCC` padding. The plugin now makes the hook
return My Music's address, so the delay is the tracklist's own on both engines (`docs/game-code.md`, "A match's song
waited on memory 4 KiB below the song table"; `game-code/PPOnline/source/bgm_start_delay.cpp`). No recomp change.

Ways of looking that served here: `BRAWL_INTERPRET=<lo>-<hi>` plus `BRAWL_TRACE_PC` on functions a mod does not patch
(the music's StrmSound came from `PrepareStrmImpl` 0x801C9F9C's r4, the task from the prepare's caller), a harness
thread polling the sound object every 4 ms across the match start, and the same probe on Dolphin for the values
that differ. Cobalt's IdleAudioFade counter (0x805A7400, its hook at 0x801BCE60 in `BasicSound::Update`) only
advances in the update of a started sound whose fade is done, so with idle fighters and no song it stands still.

## 45. REX's Sceptile: the down special drew giant polygons over the screen (bug report #551, 2026-12-09)

Prod launcher 0.2.36, v0.7.15. About half a second after Sceptile's down special in REX, huge green polygons
covered part of the screen, then brown ones, for about two seconds; Dolphin draws a small sprout that grows leaves
behind Sceptile and withers. The move plants `WpnJukainSeed`, whose model's stem (`sporut1m_shape`) is a skinned
shape with 18 position matrices in one palette: its primitive list loads them with `GX_LOAD_INDX_A` into XF rows 0,
3, ..., 51 (and their normal matrices to 0x400 + 9k), and its vertices' `PNMTXIDX` run 0..51. Nintendo's tools stop
at ten (rows 0..27, `GX_PNMTX0..9`), but XF matrix memory is one bank of 64 rows and the hardware takes a position
matrix from any of them. Aurora kept rows 30..59 as texture matrices only: the loads landed in `texMtxs`, but a
shader with per-vertex indices had `postex_mtx[10]` and `nrm_mtx[10]`, so `postex_mtx[in_pnmtxidx]` for 30..51 read
past the array (whatever the uniform held next). The game side was right: the seed's bone matrices, read from memory
during the artifact, were sane and matched Dolphin's.

Fixed in recomp windows-build 18dab65 (aurora `lib/gx`): `GXState::pnMtxTexRows` is set by an indexed position matrix load
into rows 30..59 and cleared by one into row 0 (a g3d palette loads from row 0 up, so the next skinned shape clears
it); while it is set, a draw with per-vertex indices gets `ShaderConfig::pnMtxTexRows` (a spare bit, the struct and the
saved pipeline configurations unchanged), whose shader has all twenty slots in both arrays. The normal matrices loaded
at 0x45A..0x4B3 for those rows are kept (`texRowNrmMtxs`); the console's normal memory ends at 0x45F, so there (and in
Dolphin) those vertices light with other rows' normals, here with their own. Every other draw builds the same
pipeline and uniform as before. Limits: position matrices put in rows 30+ by direct XF writes
(`GXLoadPosMtxImm` with such an id) do not set the flag; frame interpolation glides only slots 0..9 (slots 10..19 show
the frame's own matrices).

Checked on a dev build of the fix (staging's build with the changed aurora objects): the down special on Final
Destination draws the sprout as Dolphin does, frames 20-120 after the press, with interpolation off and on. Takes the
next EmissaryRecomp release.

Ways of looking that served here: the model instance's address is the same on both engines (look for the ResMdl's
address in MEM1), so its world and view matrix arrays compare directly between a Dolphin and a recomp run; the
draw dump (`AURORA_DRAW_DUMP`) shows which draws a frame gains; parsing the MDL0 object's primitive list gives its
matrix loads and per-vertex indices.

## 46. Interpolate drew jumps half way: the waiting room's banner and Yoshi's Island's birds (bug report #561, 2026-12-09)

Prod launcher 0.2.36, v0.7.15, Interpolate at 120 frames a second. The reporter saw the waiting room's search line
flash in the middle of the screen once it had scrolled off, and Yoshi's Island's background birds flicker. Interpolate
draws each matched draw at the pose between the two last game frames and kept the newest pose only for a move over
1500 units in one frame. The banner's text scrolls left about 0.008 of the screen a frame and then goes back 127 units,
past the right edge, so the in-between frame drew the whole line in the middle for one picture. Each bird (depth ~715)
stands still and then starts its flight about 170 units away, so a bird showed for one picture where it never is.
Predict already held such draws (`predict_jumps`, made for the character select's hover outline), Interpolate did not.

Fixed in recomp windows-build 3228ff8 (branch `brawlonline/bug561` bc4fc14, aurora `lib/gx/frame_interpolation.cpp`):
Interpolate measures each coupled unit's step on screen as Predict does, and a unit that moves over 0.2 (a tenth of the
screen's width) and over 4 times its step of the frame before keeps the newest pose in the inserted frames
(`interpolate_jumps`). Predict is unchanged. The `[vi] frames:` line counts the draws held (`jumps held N draws`);
`AURORA_INTERPOLATE_JUMP_LOG=1` logs each one with its step.

Checked with the harness (`harness/tests/test_scratch_b561.py`, not committed: the waiting room after an Unranked
search, and a local Mario vs Kirby match on Yoshi's Island), Interpolate 120, the window recorded with ffmpeg's
gfxcapture at up to 240 pictures a second: v0.7.15 drew the banner line in the middle 4 times in 25 s, the fix 0 times
in 40 s; on Yoshi's Island v0.7.15 drew a bird that is in neither neighbouring picture 91 times in 40 s, the fix none.
Takes the next EmissaryRecomp release.

## 47. Android: EmissaryRecomp closed 2 s after it started (bug report #565, 2026-12-10)

The Android app (KittenBrix's fork, its own release android-v0.7.15) on a Samsung SM-A156M, Android 16, Mali-G57. Its
Emissary closed about 2 s after it started, twice; its Dolphin played. The logcat had a SIGTRAP (TRAP_BRKPT) on the SDL
thread in the downloaded `lib/libmain.so`; that release's library symbolizes the frames (`llvm-symbolizer --obj`) to
`File::GetSysDirectory` < `BrawlOnlineBridge::CoreUiStart` < `CoreStart` < `BrawlOnlineCore::Start` < `RuntimeMain`.

Recomp d6e95c4 (v0.7.14, the game switch card) has `CoreUiStart` read `File::GetSysDirectory()` for Emissary's mask.
`CoreStart` called `CoreUiStart` before `BrawlOnline::InitCompat`, and on Android `InitCompat` is where the Sys folder is
named: the fork's core patch (`tools/android/brawl-online-core-android.patch`) calls `File::SetSysDirectory` there from
`BRAWL_ONLINE_SYS_DIR`, which the app's `Online.java` sets. Dolphin's `GetSysDirectory` keeps its first answer, and on
Android it asserts that the folder was set, so the first call ended the program. Desktop builds find Sys beside the
executable, so nothing changed for them. Every start of the Android build since v0.7.14 makes this call.

Fixed in recomp windows-build 730c94c: `InitCompat` runs before `CoreUiStart`. It adds no on-screen message, so the
UI hooks are still in place before the first one. Not run on a phone here; the Android build has to take it in (the
fork merges windows-build), and so does the next EmissaryRecomp release.

The same report's room join was refused by mm with "That room plays another game." The friend's room ran another
build, and the Android launcher cannot switch games yet: its shim answers `gameSwitchRequest` with "Not available on
Android yet", and it logs that once a second while signed in.

## 48. REX: a crash in a match = a load through a null pointer read low memory (bug report #571, 2026-12-10)

Prod launcher 0.2.39, v0.7.16, REX Raturdays room set, Green Hill Zone, Fierce Deity against Master Chief (both players
on EmissaryRecomp). About 4 min (frame ~15,400) into the game the recomp died: `exception 0xc0000005 ... (read
0x1d964829ea3)`, `guest pc 8005f814 lr 8005fb44 ctr 80026420`, r3 = 0x5D1C9EA3, r4 = 2, r0 = 0x80, r12 = 0. The
faulting address is in no module (compiled code of the JIT): `fn_8005F814` (an effect manager function) runs in the
interpreter because REX's codes put hooks at 0x8005FB1C and 0x8005FB44 (the console.log's `code at 0x8005FB1C changed:
function 0x8005F814 now runs in the interpreter`).

The hook at 0x8005FB44 (`C205FB44` in REX's GCT) runs when the byte at r13-0x42C0 is 0x80. It takes the effect handle
`*(r1+0x2C)` into r12 and, for i = 0..2, loads an object from `r12 + 8`, `0x10` and `0x18`; for each one not null it
makes two virtual calls (vtable +0x28, +0x1C). The handle is 0 when the effect was not made (`fn_80064398` fills it).
On Dolphin, which maps nothing below 0x80000000 for a Wii title with translation on, the three loads read 0 ("Invalid
read from ...") and the hook does nothing. The lean window masks every address with 0x3FFFFFFF, so the recomp read
MEM1's low memory: 0x80000008 and 0x80000010 are 0, but 0x80000018 is the disc's Wii magic word 0x5D1C9EA3, so the
third pass took it as an object and `lwz r8,0(r3)` read 0x5D1C9EA3 (no backing) and crashed. The opponent's recomp left
mm 9 s later with no game report either.

Fixed in recomp windows-build aa9eaad (457c28d): every guest load of the interpreter and the JIT,
where mod code and every function a mod patches run, reads 0 below 0x80000000 (`GuestLoadUnmapped` and the
`GuestLoad*` / `GuestPsqL` helpers in `runtime/src/ppc_interpreter_internal.h`; in `jit_x64_mem.cpp` each load tests the
effective address's top bit and writes 0 in cold code: integer loads, lmw, lfs/lfd, psq_l through its shim). Translated
code keeps its masked loads (the game's own code, where Dolphin logs no such read). That completes §42's stores: a
store below 0x80000000 is still only dropped on the checked path (MEM1's first page, flagged pages).

Tests: since §42 the JIT memory tests crashed in their store-group stage (a group at 0x7FFFFFF0 has
its stores dropped, then loaded 0x7FFFFFF8, which has no backing); they pass now, with the coverage check updated
for the slow paths §42 made go on in MEM1's first page, and the frame tests no longer put a stack below 0x80000000
(it reads back 0, as on Dolphin). New stage `loads below 0x80000000`: every load form at 0x8, 0x18, 0xFFC, MEM1's and
MEM2's physical views and 0x7FFFFFF0, against the same load of zero bytes, in both engines.

Checked: the runtime's interpreter and JIT test programs on Windows (memory, differential in five configurations,
interpreter call forms, float, integer, generic, branch: all pass); a full build of the fix (core lock 6e129679c, no
code variants) in the harness's `test_unranked_crossplay`, against a recomp (2 games, 3,996 checksums) and against a
Dolphin (2 games, 10,759 checksums), 0 mismatches. Not reproduced: the crash itself (it needs the effect not to be made
while the hook's byte is 0x80, in a REX match).

Takes the next EmissaryRecomp release. Players on older recomps still crash there; nothing changes for Dolphin.

## 49. REX Raturdays: a match closed with "Uniform size exceeds maximum" (bug report #579, 2026-12-10)

Prod launcher 0.2.39, v0.7.16, REX Raturdays room set, Mach Rider against Sceptile on Green Hill Zone. Twice in the
player's logs the recomp ended a game with `[aurora::gx] Uniform size exceeds maximum: 3936 > 3840` and `FATAL abort
signal 22`; the player tied it to Mach Rider's up special catching the ledge.

The cause is §45's fix (recomp 18dab65, first shipped in v0.7.16). A draw with per-vertex matrix indices made while
`GXState::pnMtxTexRows` is set gets all twenty slots in both `postex_mtx` and `nrm_mtx` (40 matrices, 1920 bytes). When
that draw is also lit (eight lights, 656 bytes) and a texgen has a dual-texture post matrix, which adds the whole
`postmtx` array (20 matrices, 960 bytes), its uniform block passes aurora's `MaxUniformSize` (3840), and
`build_shader_info` treats that as fatal. The cap is real: SDL's Vulkan backend binds each uniform block as a 4096-byte
window.

Fixed in recomp windows-build a227f3c (aurora `lib/gx`): a shader whose block would pass the cap gets
`ShaderInfo::compactPTTexMtx`; its `postmtx` holds only the post matrices its texgens name, in slot order, each texgen
reads its rank there, and `build_uniform` uploads the same ones. The largest block such a shader can have is exactly
3840 bytes (a `static_assert` adds up every part). Every shader that fits keeps the whole array, so its code, its SPIR-V
and players' cached pipelines are unchanged.

Checked with the player's replay of the game (its recording ends 3 s before the crash, so the replay alone plays
through on any build) and test builds that set the rows-30+ layout on every draw with per-vertex indices: stock aurora
aborted 6 s in (`3872 > 3840`); with the fix all 2,159 frames played with no checksum mismatch, 26 shaders took the
compact array (2960-3168 bytes), and frame 600 is pixel-identical to an unforced run's.

Takes the next EmissaryRecomp release. v0.7.16 players can still hit it in REX matches whenever a palette that reaches
rows 30+ (Sceptile's down special is one) meets such a draw; nothing changes for Dolphin.

## 50. Every start lost the settings and asked for the game again (bug report #592, 2026-12-10)

**Symptom** (launcher 0.2.42, v0.7.17, Windows 11): each start of EmissaryRecomp brought back the first-time settings
and the game picker, and with the launcher open the picker came up again and again in the background.

**Cause:** the player's `UserData/Config.toml` began with 548 NUL bytes (a write cut short: Windows had written the
file's length but not its bytes), then the settings. toml11 refuses that first line, so the runtime used its defaults
(console.log: `first start: quality HIGH` at every start, no `widescreen=` after `Config.toml loaded`) and, with no
`dvd_root`, asked for the game. The recomp's `WriteSetting` and the launcher's `emissaryConfig` both kept every line
they read, the NUL one too, so what the player set or picked was written after it and lost at the next start. The game
switch snapshot makers are seeded from the same file (`seedPlaybackUserData`), so each hidden maker showed the picker's
message box until the launcher ended it after 2 minutes (main.log: `snapshot maker of ... took too long: ended`, five
games in a row about every hour).

**Fix:** recomp `brawlonline/config-nul` 62fc019 (merged into `brawlonline/windows-build` aa00f84): `ParseConfig`
leaves NUL bytes out (logs `left out N NUL byte(s)`), `WriteSetting` writes none back and goes through a temporary file
renamed over Config.toml, and `GameFolder::EnsureConfigured` asks nothing with `AURORA_HIDDEN_WINDOW` set (logs and
ends). Launcher: `emissary_config` leaves NUL bytes and leading blank lines out, and `prepare_emissary_launch` writes
Config.toml through a temporary file too, so the launcher alone heals the file at the next Play on any recomp
version. Tests: recomp `runtime_config_tests` (the report's layout; the unfixed header fails it) and the launcher's
emissary test "leaves out NUL bytes"; the report's own file through the fixed runtime reads `dvd_root` and
resolution 3 and is written back clean.

## 51. Smashville's clock face stood at midnight against a Dolphin (board card, 2026-12-11)

**Symptom:** a Dolphin player could tell every time that a Smashville opponent played on EmissaryRecomp.

**Cause:** `OSGetTime` (0x801E1B34) is a native override (`OS__GetTime_HLE`, `hle/os/os_time.cpp`), and a native has
no patch guard, so our P+ plugin's replacement of it (`stage_clock.cpp`: a stage module's call in an online match gets
a fixed 12:30 on every machine) never ran, as with `PADControlMotor` (§35). A stage read the recomp's own time base,
which counts from 2000-01-01 00:00 at the program's start. Smashville's clock face (`st_village` `fn_70_CFAC`, drawn
only) showed about midnight on the recomp and 12:30 on the Dolphin; REX Raturdays' Fancy Ruins, built by day from 6:00
to 18:59, would build its night version against a Dolphin's day version, a desync from the first frame.

**Fix:** recomp 3ee0294 (`brawlonline/windows-build`): while `OSGetTime`'s first word is not the game's own `mftbu r3`,
the native hands the call to `GuestCodePatch::RunPatched`, as a translated function's guard does. Translated callers
set lr before the call (the plugin tells a stage's call by it). Checked in a crossplay Direct game on Smashville: the
two hand angles (-15 and -180 = 12:30) are the same on both with the fix; v0.7.18 read -0.5 and -6 (00:01) on the
recomp. Both games were in sync either way.

**Not changed:** outside a stage module's calls, the recomp's clock still starts at 2000-01-01 00:00 (a Saturday)
when the program starts, where Dolphin's is the PC's local time. The stage select picks Smashville's time of day
from it, and the joiner takes the host's, so a recomp host's Smashville is the night version for the first hours of
a run.

## 52. Green Hill Zone's grass flickered dark (bug reports #609 and #615, 2026-12-11)

**Symptom:** on EmissaryRecomp, the grass on the front face of Green Hill Zone's stage, and a patch of grass in the
background, flashed dark for a frame or two at a time, from about ten seconds into a match, in P+ and REX. The top of
the stage did not change, and Dolphin's grass stays at one shade. Both reports came on launcher 0.2.44, the first
release in which our plugin no longer bypassed the recomp's native model draws (3dbb0a4d2), so those draws ran again
for every model.

**Cause:** a native nw4r model draw (`hle/g3d_native.cpp`) is recorded on the game thread and replayed later by the
draw worker (`G3D_NATIVE_ASYNC=2`). The light-load event (`kRecLoadLightObj`) held only the `GXLightObj`'s guest
address, so the replay read the object when the worker reached it. nw4r rewrites G3DState's light objects in place
with the next model's view-space lights, and by then the game thread often had: the grass's lit faces took another
model's light. Matrices and fog were already recorded by value; the lights were not.

**Fix:** recomp 34a0a72 (`brawlonline/windows-build`): the event carries the object's 13 XF words (from +0x0C), read
at recording, on the native path (`RecLightObj`) and the translated one (`GX__LoadLightObjImm_HLE`), and the replay
loads them (`GX_HLE_LoadLightObjWords`). In a recorded offline P+ Green Hill match (Interpolate 120, MSAA 4x), the
grass face's brightness flipped between two levels in 348-627 of 6000 captured frames on v0.7.19, every run, and in
none with the fix (two runs). `AURORA_GX_THREAD=0`, `AURORA_GX_SYNC_EVERY=1` and `G3D_NATIVE=0` each hid it as well;
`G3D_NATIVE=2` logs the same menu-model mismatches with and without the fix, none on a light event.

**How it was found:** Windows' window capture (ffmpeg `gfxcapture`) does record it; a whole-frame brightness check
missed it, and measuring only the grass face's rectangle showed the two levels. `BRAWL_PAD_SCRIPT` SHOTs at fixed game
frames gave which frames were dark (they differ from run to run), and `AURORA_DRAW_DUMP` showed no pipeline, texture
or draw-count difference between dark and light frames. The A/B switches above then narrowed it to the draw worker.

## 53. The older CPUs' engine desynced every online game (bug report #617, 2026-12-11)

**Symptom:** a player on an i7-3770 (Ivy Bridge: AVX, no AVX2 or FMA, so the loader starts `engine_usa_v2.dll`) played
EmissaryRecomp v0.7.19 for the first time and desynced two Ranked sets in a row against two different opponents, each
game within 10-50 seconds, until both sets were cancelled and the 12-hour Ranked cooldown came. The same PC's Dolphin
sessions that day had none. Every desync log looked the same: the random-number parts equal, the fighters' part
different, and the fighter lines off in the last float bit (`x 0.59` against `0.5899999`, `y -9.64217` against
`-9.642168`). That is a float result, not a random draw (unlike §41's "6 draws ahead").

**Cause:** in the v2 build (`-march=x86-64-v2`) there is no FMA instruction, so every fused multiply-add (the
translated code's `std::fma`, the paired ops' per-lane `std::fmaf`, the JIT's helpers, `__builtin_elementwise_fma` in
the natives) is a call to `fma`/`fmaf`, which `engine_usa_v2.dll` imported from the UCRT (`api-ms-win-crt-math`);
`engine_usa.dll` imports neither. ucrtbase's `fma` and `fmaf` test a flag (ucrtbase+0x1007D0 on Windows 11 22631) and
run `vfmadd213sd/ss` when the processor has FMA3; without it they run a software path that is not fused. With the flag
cleared on this PC, 2.6 M of 50 M random `fmaf` and 3.1 M of 50 M `fma` results were 1 ulp off the instruction's. So
the v2 engine matched everyone on any PC with FMA (every test PC, and the replay corpus passed on it), and drifted
from everyone on the PCs it exists for. `_set_FMA3_enable(0)` does not reach that path; the flag does.

**Proof:** v0.7.19's release with the OldCPU zip's engine (`BRAWL_ENGINE_V2=1`): corpus replays 001-004 pass on
both engines as shipped; with ucrtbase's flag cleared in the running v2 process (WriteProcessMemory after start),
001 desynced at frame 420 and 004 at frame 882.

**Fix:** recomp cbb9bcd (`brawlonline/windows-build`) `runtime/src/host_fma.cpp`: the engine defines `fma` and `fmaf` itself
when built for x86-64 without FMA, so its calls never reach the UCRT. Both give the instruction's bits: one rounding
of the exact sum in MXCSR's rounding mode, DAZ flushing subnormal inputs and FTZ flushing a result that is tiny after
rounding (as the instruction does: one that rounds up to the smallest normal stays). `fmaf`: the float product is
exact in double, the double sum rounded to odd (2Sum) then converted; in a directed mode the double sum converts
directly. `fma`: when the factors' significant bits fit 53 (and the product is normal) `x*y + z`; else the exact
106-bit product and z added in 128-bit integers and rounded once. 480 M cases (four rounding modes, with and without
FTZ/DAZ; random bits, game-like values, subnormals, specials, cancellations, sums at the rounding point, float ties)
equal `vfmadd` bit for bit; `mkw_host_fma_tests` keeps a smaller run (skipped on a CPU without FMA). It is also
faster than the UCRT's software path: `fmaf` 5.4 against 44.9 ns, `fma` 5.5-12.3 against 17.9-51.6 ns a call. A v2 engine built with it imports no
`fma`/`fmaf` and played 001-004 in sync to the end with ucrtbase's flag cleared. Unreleased at writing: players on
such CPUs keep desyncing until the next EmissaryRecomp release.

**How to test an older CPU's engine on a PC with FMA:** `BRAWL_ENGINE_V2=1` starts `engine_usa_v2.dll`, but on such a
PC its C-library calls still reach the instruction; clear ucrtbase's FMA3 flag in the process too (find its offset by
disassembling ucrtbase's `fma` export: the `cmp` against a dword before the `vfmadd213sd`).

## 54. A hole in Lucas's face flickered as he moved (bug report #618, 2026-12-11)

**Symptom:** on EmissaryRecomp with frame interpolation (the reporter: Interpolate, 120 FPS), Lucas's face showed a
small hole that flickered while he moved, in REX and in P+ Training. Close up it is the lines of his brow and eye,
and the edges around them, showing through his face for one presented frame at a time; it is never there with
interpolation off, and it does not depend on the native model draws (`G3D_NATIVE=0`) or on coplanar depth
(`SPM_NO_ZFREEZE=1`).

**Cause:** aurora's frame interpolation (`lib/gx/frame_interpolation.cpp`) pairs a palette draw's matrices with
last frame's by content: a mesh split across draws repeats its bones' matrices byte for byte, so a slot with no
partner of its own can borrow a sibling's, and draws that share a matrix are one coupled unit that moves as a whole
(§18, #358). When the draws holding a matrix had different matrices at that slot last frame, the lookup was
ambiguous and the slot unresolved, and an unresolved slot makes its whole unit keep the frame's own pose in the
inserted frames. One of Lucas's draws has two slots that are equal in one frame and not in the frame before, so a
unit of 34 of his draws stayed put while his other units moved half way, and the parts of his face slid apart.

**Fix:** recomp 95c8da0 (`brawlonline/windows-build`): in an ambiguous run, each slot of a draw that matched takes
its own partner's matrix at the same slot (the palette address the pairing already trusts); a draw with no partner
of its own still makes its unit keep its pose. A per-draw trace in a recorded offline match (Final Destination,
Lucas walking, Interpolate 120) had 11-45 draws in such units in most traced frames on v0.7.19, none with the fix,
and the arc that showed in most inserted frames is gone. Predict showed it rarely either way (0 and 1 of 48 captured
frames in the same window). `tests/frame_interpolation_test.cpp` builds the file on its own (`gx_fifo_tests` has not
built since the SDL_GPU renderer); its #618 cases fail before the fix. Unreleased at writing.

**How it was found:** the harness recording at 1920x1080 (`video.window_width`/`window_height` through
`PPHARNESS_RECOMP_TOML`, Lucas dashing next to Kirby so the camera comes close) with crops that follow his hair;
the arc came on a 4-frame period at 240 captures a second, the inserted frames. A private exe with one rebuilt
object (`frame_interpolation.cpp` compiled with the build's own command, put into a copy of `libaurora_gx.a`,
linked from the `WiiCompiled.exe` edge's inputs) logged each draw's reason for not moving: the rejected unit, then
the ambiguous slots inside it.

## 55. A CRT filter (board card, 2026-12-12)

**Ask:** a CRT mode for EmissaryRecomp, as realistic as the best CRT shaders, an on/off switch unless real CRTs call for more than one mode. Brawl was made for a television, mostly the Wii's own AV cable (composite, 480i) into a consumer set.

**Research** (libretro's shader threads and the shaders themselves): the shaders most often called closest to a real tube are crt-guest-advanced (guest.r; said to have overtaken CRT-Royale), CRT-Royale (TroggleMonkey, physically modelled, heavy), the Sony Megatron Colour Video Monitor (MajorPainTheCactus; full-strength masks that need an HDR screen's brightness) and Lottes' single pass. They share the same steps: the signal's bandwidth, the tube's gamma, a Gaussian beam per scan line whose width follows its brightness, a phosphor mask at the screen's pixels, brightness given back for what the mask takes, then glow and glass. What separates real CRTs for a Wii game is the set and the cable, not the shader: at 480i a consumer TV barely shows scan lines (the two fields interleave; slot-mask sets often show none at 480 lines), while a PVM/BVM studio monitor (or an EDTV/HD tube) on component at 480p shows clear but thin ones and is sharper. Hence two modes, not one: **TV** and **PVM**.

**Options > Graphics > CRT filter** (OFF / TV / PVM), above Sharpening; Sharpening's row hides while it is on (it does nothing under it). `[video] crt = "off" | "tv" | "pvm"`, `aurora_set_crt_filter`, and the `video:` log line names it. Display only. New text for Sarah's review: the row's label "CRT filter". The row has no hint line (removed on Brawl Online's board, 2026-12-12, recomp d99ceae).

**The pass** (aurora `gpu.cpp` `g_CrtPipeline`, in `draw_present_picture`, one draw at the window's pixels; the menus over it are not filtered):

| Step | TV | PVM |
|---|---|---|
| Cable bandwidth, gamma space, per line: luma / chroma (YIQ) Gaussian, in game pixels | 0.60 / 1.70 (colour bleed), 7 taps | 0.35 / 0.35, 3 taps |
| Tube gamma | 2.4 | 2.4 |
| Beam sigma (lines), dark to bright, energy-normalized | 0.42-0.60 (lines barely show) | 0.18-0.34 |
| Mask, strength | slot mask, 0.30 | aperture grille, 0.45 |
| Glass | curved (0.030 x, 0.045 y), rounded corners, darker toward them | flat |

The scan lines are the game's own: 480, fewer when it renders below 480 lines (the 0.25x-0.75x resolutions). Masks are RGB triads 3 pixels wide on a picture 1300 pixels tall or more, magenta/green pairs 2 wide below that (1080p); the slot mask breaks every 4 rows (3 below 1300). Under 3 screen pixels a line (1080p is 2.25) the darkest beam widens toward the brightest so thin lines don't beat against the pixel rows. The mask's lost light is given back by its mean; what then passes white spills a fifth into the other channels (bright phosphors glowing over their neighbours, so whites stay white). Then the screen's gamma (2.2) and the player's brightness, contrast and vibrance. Cost: 28 texture reads a pixel for TV, 12 for PVM, for the game's picture only.

**Checked:** recomp 4c98d30 (`brawlonline/windows-build`) built and run on replay 004 with `AURORA_CAPTURE_PRESENTED=1` shots.txt captures: TV and PVM at 1920x1080 and 2382x1340 on Vulkan, TV on Direct3D 12 (RTX 4070), and OFF for comparison. The parameters were tuned first on a numpy copy of the shader over a 1080p frame. Not run on macOS (Metal; the shader keeps to the dialect both languages take) nor on a weak GPU. Screenshots: `run/artifacts/emissary-crt` (local, ignored). Unreleased at writing.

## 56. Locals Mode (board card, 2026-12-12)

**Ask:** a fourth CRT setting, Locals Mode: the game on the CRT of a room at a local tournament, matched to a POV shot in a tournament video (a silver 14" CRT on a grey table, a cream wall under a window with bare trees), photoreal, with the faintest head sway; a crowd track from a tournament recording behind it, looped from about 5 s to 9:20 with a fade out and back in, and its own Crowd Volume slider shown only in this mode; while it is on, the game at 480p (the player's own settings untouched), curved CRT, the picture exactly on the TV. A follow-up asked for more realism over a 1:1 match: a rounder, bulging glass, a screen less inset, the TV reaching back to the wall, and real photo materials.

**What it is:** Options > Graphics > CRT filter: OFF / TV / PVM / **LOCALS MODE**; under it, while Locals Mode is on, **Crowd Volume** (0-100%, default 100). `[video] crt = "locals"`, `[audio] crowd_volume`. Recomp `e8cf073` (code, the room, `tools/locals_scene`) and `5b07877` (the crowd track alone) on `brawlonline/windows-build`.

- **The room** is a still rendered offline in Blender 4.5 Cycles (`tools/locals_scene/scene.py`). The camera and the TV were solved jointly against the shot (rms 2 px). The solve's wall depth is loose under a long lens, so the wall was brought forward with every wall feature moved along its camera ray, and the TV is 0.44 m deep against it. Materials are CC0 photo maps (Poly Haven's beige wall, ambientCG's plastics, metal and plaster), with dust on top faces and smudged glass. The window shows Poly Haven's gray_pier HDRI (bare trees, overcast). Tone mapping is AgX Medium High Contrast. Three pictures go to `Sys/Resources`: the room with the glass's coverage in alpha, the light a white screen throws on the room, and the glass's UVs (16-bit each, packed).
- **aurora** draws it in one pass over the whole window (`draw_locals`, crt 3):
  - window -> still through a homography: a cover fit centred on the TV, a 1.5% margin, and a sway of a few hundredths of a degree;
  - the room in linear light, plus the screen's light times the picture's mean colour (not on the glass itself);
  - on the glass, the picture through the glass's UVs: the TV filter's signal and beam, no phosphor mask (the screen is a few hundred pixels tall), overscanned, a little halation;
  - grain.

  Without the files it shows as TV. Its textures (~40 MB) go when the mode is off.
- **480p at 4:3:** `DisplaySettings::SetLocalsOverride` renders 480 lines at 4:3 (Brawl Online's core draws any shape live; 16:9 letterboxed where it can't). `Current`/`Latest` and Config.toml keep the player's values.
- **The crowd:** its own SDL stream, Ogg Vorbis via vendored stb_vorbis 1.25 (MIT), the whole file looping (the fades are baked in), gain = master x not muted x Crowd Volume. It was mixed to -17 LUFS (from -10.7), meant to match the game's own level; that wasn't measured against the game.

**Research on models** (a background agent, 2026-12-12): no free download of a photoreal silver late-90s CRT. Poly Haven's CC0 `television_02` is an 80s box with a flat, inset screen. The best shape matches are on Sketchfab, CC-BY, behind a login: rhcreations' "Small CRT TV" (silver, deep back, flush screen, noisy texture) and sixonetwo's Philips 14" photoscan (black, logo). So the TV stays modelled in the script, under the photo materials.

**For Sarah:**
- **New text to review:** the value "LOCALS MODE"; the row "Crowd Volume" with the hint "Left and right change it." (the same hint as the other sliders). The CRT row's hint was removed afterwards (recomp d99ceae): the row has none.
- **Rights:** the crowd track is a third party's YouTube recording, redistributed in public releases. It is on its own commit so it can be dropped or swapped for a licensed or self-recorded ambience. The room is our own render; only its layout follows the video.

**Checked:**
- Replay 004 with presented-picture captures:
  - Vulkan at 1920x1080, 2560x1080 and 1280x960;
  - Direct3D 12 at 1920x1080 (RTX 4070).
- The log: `display: aspect 0, render 480 lines (1x)` with the saved 2.25x kept; the scene uploaded; the crowd stream open.
- TV mode unchanged.
- Not checked: the crowd by ear (test windows are muted), Metal, a weak GPU, switching the mode off from the menu mid-game.

Screenshots: `run/artifacts/emissary-locals` (local, ignored). Unreleased at writing.

### 56.1 The bought TV and smaller files (same day)

**Ask:** use a 3D CRT model Sarah bought (royalty-free), and keep what clients download small; the scene is static under a narrow view, so it shouldn't draw a model's vertices every frame.

**Done** (recomp `0e03e03`):
- **No vertices at run time, as before:** the model only exists in the offline render. The game draws four pictures in one full-window pass.
- **The TV** is the model, *Vintage CRT TV 13in* (a Sony Trinitron, charcoal, 4K PBR maps), in place of the one modelled in the script. It is scaled so its screen matches the solved screen's width (x1.16), and its feet land within 0.1 mm of the old table height. Its back is 1.5 cm off the wall, which moves to suit (0.50 m deep). The model is not in the repo; the README says where `scene.py` expects it.
- **Brand marks:** the camera sees SONY under the screen and TRINITRON on the bezel. Both are inpainted out of every map (`tools/locals_scene/debrand.py`). SONY is also raised geometry sitting in letter-shaped holes, so the letters are pressed flat into the bezel and given the bezel's own texture mapping. The rear labels face the wall. The generic button labels (TV/VIDEO, VOLUME, CHANNEL, POWER) stay.
- **The glass** is the model's own screen faces, found by their UV island, with the scene's glass material. The uv pass maps the island to the raster with 3.5% overscan. It is flatter than the old bulge: a Trinitron is flat top to bottom.
- **Size:** the room and the light ship as JPEG (q95 / q92, 4:4:4, decoded by vendored stb_image 2.33, JPEG only), and the glass's coverage as its own grey PNG. That is 820 KB, down from 4.5 MB; the room alone went from 3.9 MB to 0.55 MB, under one level in 255 off on average (the render is denoised). The crowd track (4 MB) is unchanged.

**Checked:** replay 004 on Vulkan at 1920x1080 and 2560x1080, and on D3D12 at 1280x960. The scene loads and the picture sits on the model's glass. Screenshots: `run/artifacts/emissary-locals/model-*` (local, ignored).


## 57. Mute found on, and the Controllers row grey for good (board card, 2026-12-12)

**Reports:** Mute was on in a staging profile without anyone choosing it, and prod players had no sound until they found the Mute row on. Separately, after Options > Controls > Controllers (OPEN), the row stayed grey for the rest of the run.

**Mute: nothing turns it on behind the player's back.** Only two things write `[audio] muted`: the menu's Mute row (and the F10 overlay's checkbox), and the Mute shortcut, the backslash key by default. Not the launcher: the only `muted = true` it writes is in the hidden snapshot maker's own Config.toml (`snapshot-maker/UserData`, `manager._makeEmissarySnapshot`). That copy is made from the player's file, never the other way, and the maker's portable root is its own folder. No prod report's Config.toml has the maker's settings (`volume = 0.0`, `texture_replacements = false`). Of ~200 prod reports with an EmissaryRecomp Config.toml (11-26..12-12), two have `muted = true`. In #554 every run in the zip started unmuted, so Mute came on during the last run. On a US keyboard the backslash key sits right above Enter, which is START on a keyboard (and on ISO keyboards SDL reports the key next to Enter as backslash too). A press there mutes silently. Mute is saved, so every start after is silent too, and nothing on screen said so. The staging profile (b) started its 12-08 run unmuted and its next one (12-12) muted, with no run and no agent edit of the file found between, so Mute came on during the 12-08 run, as in #554.

**Fix** (recomp `brawlonline/windows-build` 6e931e7, local, staging not rebuilt):
- The shortcut is not a shortcut while the same key plays a button, either in the recomp's own keyboard bindings or in Dolphin's Controllers settings (GCPadNew.ini: `BACKSLASH` and the other DirectInput key names). Escape already worked this way; `EscapeIsAGameKey` is now `KeyIsAGameKey(code)`.
- Pressing it shows the menu's own Audio label for 3 s along the bottom ("Audio: Muted" or "Audio: N%"). No new text.
- Every change of Mute logs `[audio] Mute on|off (the options menu | \ key)` in console.log, so a report shows when and how.

Checked on a portable copy of the build: two backslash presses posted to the window logged `Mute on (\ key)` then `Mute off (\ key)`, saved `muted = true` then `false`, and showed the notice.

Not done (for Sarah to decide): changing the default shortcut (to none, or to a key far from Enter), and a lasting mark while muted.

**Controllers row:** EmissaryRecomp starts the netplay Dolphin with `--controllers` (`DolphinControllersOpen`) and greys the row while that process lives. `MainWindow::ShowControllersOnly` quits Dolphin on the Settings dialog's `finished`. But `SettingsWindow::closeEvent` (Dolphin's own) saved the config without calling `QDialog::closeEvent`, so the title bar's X (or Alt+F4) only hid the dialog: no reject, no `finished`. Dolphin went on running unseen with the game's job holding it, and the row stayed grey until the game closed. Only the Close button at the bottom (or Escape) ended it. Reproduced with the staging Dolphin: WM_CLOSE on the Settings window left the process running after 10 s; Escape ended it in 0.5 s. The launcher's own "configure controllers" uses the same `--controllers` start, so the same applies there. Fix in Dolphin (`Config/SettingsWindow.cpp`): `closeEvent` calls `QDialog::closeEvent` after saving, so the X rejects as Close does. It ships with the launcher's Dolphin, not with EmissaryRecomp.

## 58. A GameCube controller's triggers and layout in Options > Controls (bug report #635, 2026-12-12)

**Report:** LUIG#1 (launcher 0.2.46, EmissaryRecomp v0.7.21, a GameCube controller on a Wii U adapter, every Dolphin.ini SIDevice 12 so the recomp's own reading plays it) found setting a GameCube controller's triggers in the recomp's settings annoying, and its default bindings wrong. Their Config.toml's `[controller]` lines were all twelve buttons, set one by one to what aurora's GameCube default already is (`b = "west"`, `x = "east"`, `z = "right_shoulder"`, `l = "misc3"`, `r = "misc4"`).

**Causes** (recomp `runtime/src/settings_overlay.cpp`, `settings_menu.inc`):
- **Binding L or R.** A press of A on Button: L waits for an input (`PollRebind`). A GameCube trigger is an analog axis that passes half (16384) long before the click (SDL's `misc3` / `misc4`) at the end of its travel, so a normal pull bound L to "LEFT TRIGGER (LT / L2)" at half, a digital L half way down that a GameCube controller doesn't have; only a pull all the way within one frame got the click.
- **The defaults.** The `[controller]` lines are positional names shared by every pad (`ApplyConfiguredMappings`), written by every rebind and by the Button layout row. A GameCube controller isn't positional in SDL: its B is `west`, its X `east`, Z the right shoulder, L and R's clicks `misc3` / `misc4`, and it has no left shoulder, Back or Guide. So lines from an Xbox or Switch pad (this player's Dolphin setup is a Switch Pro Controller), or either Button layout (both put L and R on the shoulders and Z on Back), put B and X on each other and L, R and Z on nothing. On top of that the rows named the GameCube buttons by an Xbox pad's: Button: B read WEST (X / SQUARE), X read EAST (B / CIRCLE), even when right.

**Fix** (recomp `brawlonline/windows-build` 522a08b, local, staging not rebuilt):
- On a GameCube controller (SDL's GameCube type, or the adapter's 057E:0337) a trigger pulled for a binding waits for its click; the analog trigger is bound only if it is let go without one (a plugged trigger has no click).
- The shared `[controller]` lines don't play on a GameCube controller, as they already didn't on a Wii U Pro Controller; its own changes are kept in its `.controller` file (aurora's `PADSerializeMappings`, loaded when it connects) and no longer written to the shared lines.
- Its Button layout row reads GAMECUBE and puts its default layout back; its Button rows name the GameCube button (A, B, X, Y, START, Z, L, R, the D-pad's), the words the rows' own labels use. New text for review: the value GAMECUBE (the F10 overlay's "GameCube" preset button's word).

**Checked:** the runtime's unity batch with the changed files compiles (`-fsyntax-only`). Not run with a GameCube adapter (test runs use none); an SDL virtual joystick with the adapter's 057E:0337, as the raw-axes fix was tested, could drive `PollRebind`.

## 59. Choosing the monitor in Options > Graphics (bug report #637, 2026-12-12)

**Report:** CHIA#142 (launcher 0.2.46, Windows 11) had the recomp in borderless fullscreen and found no way to put it on another monitor. Asked for alongside: the row follows a screen the player moved the game to by hand (Win+Shift+Arrow) and doesn't move it back, and the screen is kept for the next start.

**What was there:** Win+Shift+Arrow already moved a borderless game (and recomp 13da2a8 keeps it on that screen when it goes back to a window), but nothing in the game said so, and a fullscreen game's place was never saved: `window_x` / `window_y` follow only a window (`aurora_events.h`, `WindowPlacementPersistence`), and SDL opens a fullscreen window on the screen nearest the saved window place's centre. So a game moved to the TV opened on the old monitor again at the next start.

**Change** (recomp `brawlonline/windows-build` df905e0, local, staging not rebuilt):
- Options > Graphics has a **Monitor** row under Display, only with 2 or more screens. Its value is the screen the game is on now (the system's name, with its number when two share a name), read every frame, so a game moved by hand shows its new screen; the row moves the game only when changed. A window is centred on the new screen; borderless and Exclusive leave fullscreen, centre the window there and go fullscreen again (Exclusive takes that screen's mode). aurora: `aurora_get_display_count`, `aurora_get_window_display`, `aurora_get_display_name`, `aurora_move_to_display`.
- While fullscreen, when the screen the game is on is not the one its saved window place opens on, the saved place moves to the middle of that screen (`aurora_window_place_on_current_display`, `WindowPlacementPersistence::FollowFullscreenScreen`). The next start opens there; on the same screen the saved place is left alone. No new Config.toml key.
- `set_display_mode(Exclusive)` doesn't return early unless the window is fullscreen on that same screen (two screens can share a mode).
- New text for review: the label Monitor; no hint line.

**Checked:** `aurora.cpp`, `window.cpp` and the runtime's unity batch with `settings_overlay.cpp` compile (`-fsyntax-only` with the build's flags). Not built or run on several screens.

## 60. Every start stopped at the first menu for a Windows user named with a letter outside ASCII (bug report #641, 2026-12-12)

**Report:** TOBB#235 (launcher 0.2.46, EmissaryRecomp v0.7.21, Windows 11, Swedish Windows whose user folder is `C:\Users\<A with dots>GARE`) had a fatal runtime exception on every Emissary start (eight starts in the launcher log, all exit 1). Each console.log ends with `Runtime error: locale not supported` about 11 s in, at `scStrap -> scMemoryChange`. No core log (`netplay/User/Logs/dolphin.log`) was written. The same player's Dolphin plays fine.

**Cause:** the launcher passes the core's paths in environment variables (`BRAWL_ONLINE_CORE`, the netplay Dolphin's User folder, and the others). The runtime read them with `std::getenv`, which on Windows gives the ANSI code page's bytes (the A with dots as the single byte 0xC4). Every other path in the runtime and the core is UTF-8. The game switch's snapshot save at the first menu (`game_switch.cpp` `Serve`, a path under the core's User folder) builds its path with `std::filesystem::path(std::u8string)`. libc++ throws `runtime_error("locale not supported")` (its `__widen_from_utf8`) on bytes that are not UTF-8, and `main.cpp` ends the run on it. Found with lldb (`br set -n __cxa_throw`) on the shipped v0.7.21: `__widen_from_utf8` < `GameSwitch::Utf8Path` < `GameSwitch::Serve` < `GameSwitch::AtLoopTop` < `BrawlOnlineCore::RunLoop`.

Under that, the core's own file calls disagreed with each other in this build. Dolphin's `StringToPath` decodes UTF-8 only under `_MSC_VER`. In the core's standalone MinGW build, libc++ reads a `char` path in the ANSI code page, so `File::Exists`, `CreateFullPath`, `Rename` and the other `std::filesystem` calls read a path one way, while `IOFile` (`_tfsopen` with `UTF8ToTStr`) and `PathToString` used UTF-8. aurora's pipeline cache and D3D12 shader cache opened their UTF-8 paths with `std::fopen` (ANSI), so for this player they never opened (`Failed to open pipeline cache ... for writing` in every console.log) and every start built every pipeline again.

**Repro:** the shipped v0.7.21 copied under `%TEMP%\b641\<A with dots>GARE\emissary-recomp` (program hard links, UserData with Codes/NAND/sd.raw, network off), started as the launcher starts it. With `BRAWL_ONLINE_CORE` under the A-with-dots folder it ended in the same way at the same point, with an empty User/Logs. With `BRAWL_ONLINE_CORE` in an ASCII folder (the program still under the A-with-dots folder) it reached the main menu and wrote dolphin.log. So the trigger is the core's User folder, not the program's.

**Fix:**
- Main b71cf91cf: `StringToPath` decodes UTF-8 on every `_WIN32` build (Dolphin's MSVC build is unchanged). `DolphinPads` builds its Config paths with `StringToPath` / `PathToString`. `BRAWL_ONLINE_SNAPSHOT_MAKER` is read with `_wgetenv`, as `BRAWL_ONLINE_BOOT_FILE` already was (#537). The maker's `getenv` had the same problem in Dolphin's own build.
- Recomp `brawlonline/windows-build` acbaf57 (local, staging not rebuilt; ships with the next EmissaryRecomp release, whose core lock must include main b71cf91cf): `env_utf8.h` (`EnvUtf8::Get`: `_wgetenv`, then UTF-16 to UTF-8) for `BRAWL_ONLINE_CORE` and `BRAWL_ONLINE_REPLAY_COMM` (CoreStart, Dolphin's controls), `BRAWL_ONLINE_DOLPHIN` (the Controllers window's command line, which already read its value as UTF-8), and `BRAWL_ONLINE_BOOT_FILE` (the snapshot's boot, the music setting's check). `CoreGameSwitched` sets the boot file with `_wputenv_s`. aurora `fs_fopen` (`_wfopen` of the UTF-8 path) for the pipeline cache and the D3D12 shader cache.

**Checked:** a private build (recomp acbaf57's changes on 522a08b, core fetched from main b71cf91cf), with the program and the core's User folder under a folder named with the A with dots, reached the main menu, kept its game switch snapshot under that folder (the save that threw), and wrote dolphin.log and `pipeline_cache.bin`. No folder with a misread name was made. Not run online, and Dolphin's MSVC build was not rebuilt (its `StringToPath` is unchanged; the maker's `_wgetenv` is the one change there).

## 62. Every start compiled every shader again on Linux (bug report #646, 2026-12-12)

**Report:** JAM#302 (launcher 0.2.46, EmissaryRecomp v0.7.21, Ubuntu 24.04, NVIDIA RTX A5000 Laptop GPU on Vulkan, driver 580.196.07) switches between P+, Cobalt and R+ in Emissary and sees the shaders compiled again every time. Each of the zip's three netplay console.logs (2026-12-12, 20:32, 20:35 and 21:25 local) prewarmed the ~3,940 cached pipelines from `pipeline_cache.bin` at 60-120 ms each (`Pipeline prewarm finished: 3935 pipelines in 34.7 s`, then 27.7 s, then 18.3 s). Two of those starts were 2.5 minutes apart. The configurations were kept (pipeline_cache.bin had them all); the compiled pipelines were not.

**Cause:** SDL_GPU's Vulkan backend makes every pipeline with no `VkPipelineCache` (`vkCreateGraphicsPipelines(device, VK_NULL_HANDLE, ...)`, "TODO: enable pipeline caching"). So a quick start relied on the driver's own disk cache still holding this game's pipelines (§19 measured Vulkan's 6.6-7.6 ms against that warm cache). That cache belongs to the driver, has its own size limit, and is shared with every other program, Dolphin's three games included. On this player's PC it held none of them from one start to the next. On the RTX 4070 here, the shipped v0.7.21 with an empty driver cache (`__GL_SHADER_DISK_CACHE_PATH` set to a new folder) built the 8,545 pipelines of a real P+ pipeline_cache.bin at 37 ms each (22.6 s). The next start, with that folder warm, took 6.2 ms each (3.8 s). Dolphin keeps its own `VkPipelineCache` file for this reason.

**Fix (recomp `brawlonline/windows-build` b2c1cbc, local, staging not rebuilt; ships with the next EmissaryRecomp release):**
- `AuroraSDL3Patches.cmake` "Vulkan pipeline cache": the device makes one `VkPipelineCache`, seeded from the file named in the hint `WiiCompiled.vulkan.pipeline_cache_file`, and every graphics and compute pipeline goes through it. With no hint, or an empty one, there is no cache, as before. The handle, the bytes it started from and why it started empty are in the device's properties (`WiiCompiled.vulkan.pipeline_cache*`). The file is a 24-byte header (magic `WCVKPC1`, CRC-32 of the data, the data's size) followed by the driver's data. Data whose Vulkan header names another vendor, device or `pipelineCacheUUID` (another GPU or driver version) is left out. So are a torn or damaged file and one over 512 MiB. If the driver refuses the data, the cache starts empty.
- aurora `gpu.cpp`: the file is `UserData/Cache/vulkan_pipeline_cache.bin` (beside pipeline_cache.bin). `save_pipeline_cache` writes the cache's data (`vkGetPipelineCacheData`) to a `.tmp` file and renames it over the old one. It skips the write when the size has not changed since the load or the last save, and on a lost device. `gfx/pipeline_cache.cpp`: a pipeline build marks the data changed. The cache writer thread, now waking every 2 s, saves it at most every 20 s once nothing is queued (a start's prewarm is one save at its end), and once more when the pipeline cache stops (`aurora_shutdown`). Most quits end with `std::exit` and never get there, so the periodic save is the one that counts. Console lines: `Vulkan pipeline cache: N MiB from <file>` or `starts empty (<why>)`, and `saved N MiB in N ms (N ms of it the driver's)`. `AURORA_GFX_FLAGS=novkcache` turns it off (A/B).
- Direct3D 12 (its own DXBC cache, §19) and Metal are unchanged.

**Checked:** a private build on the RTX 4070, with the same pipeline_cache.bin (8,545 pipelines), a new empty driver cache folder for every run, and windowed MSAA 2x:

| Run | Driver cache | vulkan_pipeline_cache.bin | Per pipeline | Prewarm |
|---|---|---|---|---|
| shipped v0.7.21 | empty | - | 37.2 ms | 22.6 s |
| shipped v0.7.21 | warm (its own last run) | - | 6.2 ms | 3.8 s |
| fix, first start | empty | none yet | 37.5 ms | 22.9 s, then saved 70.3 MiB |
| fix, next start | empty | 70.3 MiB | 7.4 ms | 4.5 s, no save (unchanged) |

Each run's driver folder was new and empty when it started (the driver writes its own copy into it during a run as well), so the fix's quick second start came from our file. The first rig had no SD card and P+ halted at its first module in every run, the shipped build's runs included. With the SD card in place: a file with one data byte flipped started empty (`damaged file (CRC)`), built cold (38.7 ms each, 23.7 s) and was written again when the prewarm ended (70.4 MiB in 467 ms, 16 ms of it in the driver; the same save took 6.9 s on the USB disk E:). The next start, with a new empty driver folder, took 7.6 ms each, 4.6 s. `novkcache` logged `off`, and Direct3D 12 started and prewarmed as before. A Linux build was not run. The player's GPU and driver are NVIDIA too, so the Vulkan path is the same one, but the speed on that machine is not measured.

## 63. R+: Roxas against a Sora CPU crashed, and Linux logged nothing about it (bug report #654, 2026-12-13)

**Report:** FIXR#152 (launcher 0.2.46, EmissaryRecomp v0.7.21, Arch Linux, GTX 1660 SUPER on Vulkan) crashed offline in R+ (`rex_`, just updated to -0½), playing Roxas (kind 0x81) against a Sora CPU (0xA2, costume 24) on stage 117. The launcher log has `EmissaryRecomp exit code: undefined, signal: SIGSEGV`. console.log ends in the match with nothing about the crash.

**The crash:** a Windows recomp synctest of the same match (R+ -0½ card, `run/scratch/b654`, built on the b621 kit) crashed every time, 7 of 7 runs, at frame ~614 or ~3,000 depending on the inputs. It crashed with the JIT off as well (`BRAWL_JIT=0`), at the same place with the same registers. The first fault is in R+'s sora_melee (a mod, so interpreted) at 0x807A0240 `lwz r0,0(r3)`, with r3 = 0xF03F0000. That is the argument pointer `acAnimCmdImpl::getArg` (main.dol 0x8013CA78, translated) returned. A dump of guest memory at the crash shows the command object (vtable 0x8045DDF0) holding a command pointer of 0x0003E960: an offset into a script, never relocated. getArg reads the command's argument list at `cmd + 4` (0x8013CAB8 `lwz r0,4(r3)`). The lean window masks 0x0003E964 onto 0x8003E964, which holds main.dol code, the word 0xF03F0000. Dolphin maps nothing below 0x80000000 for a Wii title with translation on. It reads 0 there ("Invalid read from ..."), getArg's `cmpwi r0,0` takes the no-arguments branch, and the game goes on. Dolphin playing the same pair logs this class of read itself: `Invalid read from 0x00019a40` and `0x00019a41` at PC 0x801398B0/0x801398C8 (the same PSA code with another such offset), and `0x5362d29c` at 0x8018CC0C/0x8018CDAC. The recomp folded every one of them onto real memory: low MEM1, or MEM2 through its physical view. 0xF03F0000 itself folds onto unbacked memory, hence the access violation.

§48 (#571) made the interpreter's and the JIT's loads below 0x80000000 read 0, and left translated code masked, on the reasoning that the game's own code makes no such reads. This report disproves that: a mod's data walks the disc's own code into them. A real Wii would take a DSI there; the players' reference is Dolphin.

**Fix (recomp `brawlonline/windows-build` 2d302ab, local; ships with the next EmissaryRecomp release):**
- `memory_access.h` `LeanLoadUnmapped`: a load reads 0 where no BAT maps it, i.e. anything that is not 0x8, 0x9, 0xC or 0xD in the top nibble (1x0 in the top three bits) and is not the locked cache (0xE0000000, 256 KiB). It is applied in `FlatLoad` (every translated `FlatRead*`, lfs/lfd, unpaired psq_l). A read segment range (`ResolveSegmentRange` without a write) starting there points at `kLeanZeroRange`, 4 KiB of zeros. The paired psq_l host lookup (`ppc_isa_quantized.h`) does the same. Stores and stack ranges are unchanged.
- The interpreter and the JIT test the same addresses (`GuestLoadUnmapped`; `jit_x64_mem.cpp` adds a second test, bit 29, beside the top-bit test, and its cold code sends the locked cache back to the load). Before this, 0xA/0xB/0xE/0xF loads folded onto unbacked window offsets and crashed in those engines too.

**Why Linux logged nothing:** the runtime's POSIX handler (`src/main.cpp` `PosixMemoryFaultHandler`) resumes the guest memory faults it can. For any other fault, `ReportUnhandledSignalFault` writes one line to stderr, puts back the default action and leaves the signal pending, so the process ends as the handler returns. stderr is the transcript's pipe, and its thread copies it into console.log. The process was gone before that thread read the line. Windows has `brawl_online_harness.cpp` `LastChanceHandler` (exception, exe offset, stack, guest registers, minidump), and `FaultReport::Message::Fatal` waits 250 ms for the pipe there (#514). On Linux there was neither: no handler, no wait. So no Linux crash or `FATAL` line (the abort handler's included) ever reached console.log.

**Fix (recomp 10b8d04):**
- `brawl_online_harness.cpp` `CoreWatchCrashes` on Linux puts a handler for SIGSEGV, SIGBUS, SIGILL and SIGFPE in front of the one before it (the runtime's, or the JIT's store-fault handler, which chains on its own). It runs that handler first. When that handler resumed the fault (the disposition is still a handler), it returns. When the default action is back, the process is ending, so it writes `[brawl-online] crash: signal N code C (read|write|execute at ADDR) host pc PC thread TID "name"` (one signal-safe write), then `DumpGuestCpu` (guest pc/lr/ctr/cr and r0-r31), waits 150 ms, writes the host stack as `module+offset` (`backtrace` + `dladdr`; symbolize with `llvm-symbolizer --obj=WiiCompiled 0x<offset>`; JIT code is in no module and prints raw), and waits 300 ms for the transcript's thread. The exit signal stays the same (the launcher still logs SIGSEGV). `alarm(5)` ends a report that waits on a lock the crashed thread holds.
- `fault_report.h` `Fatal()` on POSIX waits 250 ms when stderr is a pipe, as on Windows.

**Checked:** the handler block, compiled out of the file under WSL Arch with a fake runtime handler (resumes faults on one page; otherwise one line, `SIG_DFL`, `raise`) and stderr piped into a slowly copied console.log. 1000 resumed faults went on running. A null write (exit 139), `__builtin_trap` (132) and a divide by zero (136) each wrote the crash line, the guest line and a stack whose frame matched the host pc. `Fatal()`'s `[runtime] FATAL abort signal 6` reached the file. The real `brawl_online_harness.cpp` passes clang `-fsyntax-only -Wall` for Linux. A Linux release build was not run. macOS is unchanged.

**Checked (the crash):** `jit_mem_tests` (built by hand with llvm-mingw) passes its stage `unmapped loads`. That stage runs every interpreter/JIT load form and lmw at 0x8, 0x18, 0xFFC, MEM1's and MEM2's physical views, 0x7FFFFFF0, 0xA0000040, 0xB03F0000, 0xE0040000, 0xF03F0000 and 0xFFFFFFF0 (each must equal the same load of zero bytes; the locked cache must read its bytes). It also runs the helpers translated code calls (`FlatRead8/16/32`, the float loads, a read range, paired psq_l) at the same addresses and 0x3E964. It passes with defaults, `BRAWL_LEAN_ALIAS=0`, `BRAWL_LEAN_STORE_VIEW=0` and `BRAWL_JIT=0`. The old sources die there. The synctest of Roxas against Sora on the fixed build played to game set: 21,214 frames, 0 desyncs, no crash. P+ synctests of Fox against Falco at d=4 reached game set with 0 desyncs as well. Speed: WiiCompiled.exe grew by 28.7 MB. A d=4 synctest with both fighters idle (CPU-bound, ~320 frames/s) ran at the same speed over 4 interleaved rounds, base against fixed: +0.1% (rounds -1.7% to +1.7%). Synctests with moving fighters vary 1.7-2.7 ms per frame between runs of the same exe and cannot show a difference this small. A crossplay set against Dolphin was not run.

**Same cause: bug report #658 (2026-12-13, CLYD#60, launcher 0.2.46, EmissaryRecomp v0.7.21, Windows 11 26300).** A REX room game against another v0.7.21 player: SwordGanon (kind 0xA4, costume 30) against the reporter's Wario (0x17, costume 20) on Flower Garden's L alternate (slot 0x0D, `STGFLOWERGARDEN_L_FOREST.PAC`). The game hung right after SwordGanon's fighter was created (game frame 2); the window stopped answering, and the launcher logged exit 0xCFFFFFFF once the player closed it. The hang watch's dump has the game thread in the interpreter, in `BlockCache::Find`/`Refresh`, at guest pc 0x80568688 (REX's own code, from `Find`'s frame at +0x40), under `gfTaskScheduler::render`. The same pair on the REX 0½ Hotfix 1 card (`run/scratch/b658`, gprb_synctest d=2; stage picked at SSS position 0, L held for the alternate) crashed the v0.7.21 release in 3 of 3 runs, on both Flower Garden layouts, at the same frame: guest pc 0x8002DC74 (`gfTask::process`) called from `fn_8018CD84`+0xB0, on a task pointer read from 0x4E3D7844. That is the function where Dolphin logs this section's `Invalid read from 0x5362d29c` (0x8018CC0C/0x8018CDAC). Dolphin reads 0 there; the release folds the address onto real memory, and what it finds decides between a crash (here) and a loop that never ends (the reporter's PC). The build with 2d302ab played both layouts to game set (15,627 and 4,064 frames, 0 desyncs, both fighters created). Nothing else to fix; the next release has it.

## 64. REX's Subspace Emissary showed 0% as 994.7% (bug report #644, 2026-12-13)

**Report:** BLUE#727 (launcher 0.2.46, EmissaryRecomp v0.7.21, Windows 11): in REX's Subspace Emissary, 0% shows as 994.7%. Reproduced on Midair Stadium with the shipped build: Kirby at 0% drew a red 994.7%, and Mario's percent ended in 4.7 at any damage (14.7). Dolphin shows 0.0% with the same card and save.

**Cause:** REX draws the percent with a tenths digit from a display float kept beside the HUD's percent (its codes in setDamage 0x800E1588). Its percent loop (sora_melee 0x80861E08) calls `__cvt_fp2unsigned` (0x803F11F8) and then the fighter's setter 0x809E2658, whose code patch (0x80560840) does `ps_merge11 f4,f4,f4; fadds f1,f1,f4` before the store. `__cvt_fp2unsigned` loads its constants with `lfd f0/f3/f4` (0.0, 2^32, 2^31). On a Wii a double-precision write sets ps0 only and keeps ps1, so f4's ps1 is still the caller's 0.0 and the add does nothing (Dolphin, logged in the patch: f4 = 2^31, 0.0). A translated FPR is one double, so ps1 read as 2^31 too: the display float became 2^31, the tenths digit int(2^31 * 10) % 100 saturated to 47 ("4.7") and the integer part clamped to 999 ("99"). The general gap (ps1 kept through double writes) is not modelled anywhere in the recomp; this is the first game-visible case found.

**Fix (recomp `brawlonline/windows-build` e0c5d31, local, staging not rebuilt; ships with the next EmissaryRecomp release):** `runtime/src/hle/cvt_fp2unsigned.cpp`, a native body for 0x803F11F8: it runs the translated body (r3, r4, the CR fields and the stack word as before), then puts f0, f2, f3 and f4 back as they were on entry, so each keeps its ps1 as on a Wii. The result in r3 is the same, so crossplay with Dolphin is unaffected.

**Checked:** a private build, REX Midair Stadium from the same save: f4 reaches REX's patch as (0.0, 0.0), as in Dolphin. Kirby shows 0.0%; Mario 0.0, 8.0, 28.0 and 35.0% over a minute of Kirby's hits, every one ending in .0.

## 65. A driver reset on Direct3D 12 crashed while making the new device (bug report #675, 2026-12-13)

**Report:** IMPY#5 (launcher 0.2.47, EmissaryRecomp v0.7.22, Windows 11 26200, RTX 4070 SUPER driver 32.0.16.1656 beside a Radeon iGPU, Direct3D 12, Combo Mode) crashed twice in online matches, ten minutes apart. Each time the System log has an NVIDIA reset (nvlddmkm 153), console.log has a ~500 ms present, `DXGI_ERROR_DEVICE_REMOVED`, `Making a new graphics device on D3D12 (loss 1 of at most 3 new devices)`, then `exception 0xc0000005` (exits c0000409 and 1).

**The crash:** both dumps stop in the same place: `aurora::gpu::initialize` > `SDL_CreateGPUDevice` > `SDL_GPUSelectBackend` > `D3D12_PrepareDriver` > D3D12.dll > D3D12Core.dll+0x5ee4e (`mov rcx,[rcx+0x2a0]; mov rax,[rcx]; mov rax,[rax+8]`). In one, the vtable read was 0x7ffac6c061d8, which is d3d12.dll+0x161d8 for the d3d12.dll loaded at 0x7ffac6bf0000, while the process's d3d12.dll was at 0x7ffac98b0000. In the other, the same pointer led to code bytes, and the call jumped to garbage.

SDL's D3D12 driver frees d3d12.dll when its device is destroyed (`D3D12_DestroyDevice`, in §20's `gpu::shutdown`) and loads it again for the next device. A lost device whose objects are still held keeps D3D12Core.dll loaded, and D3D12Core keeps pointers into the d3d12.dll it came with. If the reload lands at another address (something took the old one during the reset), the next `D3D12CreateDevice` calls through those pointers. At start-up nothing holds a device, so D3D12Core goes with d3d12.dll and this cannot happen.

**Fix (recomp `brawlonline/windows-build` 2e97631, local; ships with the next EmissaryRecomp release):** `gpu::initialize` takes one reference of its own to d3d12.dll and dxgi.dll (`LoadLibraryExW` from System32, once, never freed), so both stay at the same address for the run.

**Checked:** a small program on an RTX 4070 (Windows 11 22631) made a D3D12 device through a loaded d3d12.dll and kept it. It then freed d3d12.dll (D3D12Core.dll stayed loaded), reserved d3d12.dll's old address and loaded it again: `D3D12CreateDevice` crashed. When the program took one extra reference first, the same steps made the device. gpu.cpp compiles with the build's own flags. No game build was made and no real driver reset was run.

**Open:** in the same program, while the first device was still held, `D3D12CreateDevice` on the same adapter gave back the same device object. After a real loss, then, a D3D12 retry likely gets the removed device as long as anything still holds a reference to it. That would explain the immediate D3D12 retry failing ("direct3d12 unsupported") in #534 and #603. Whatever is still held after `gpu::shutdown` on a lost D3D12 device was not looked for. The resets themselves (one came in a match with no Shadow in it) look like the driver side, as in [the earlier reports](#20-a-lost-graphics-device-bug-report-365-2026-11-26).

## 66. Edo Town slowed the game and skipped its sound on a GPU that couldn't keep up (bug report #682, 2026-12-13)

**Report:** LZRD#891 (launcher 0.2.47, Linux Bazzite on KDE Wayland, Ryzen 9 5900X, RTX 2070 driver 620.85.02, Vulkan) had slowdowns on Combo Mode's Edo Town (0x46) at 1440p in EmissaryRecomp, and the sound went badly out of step. Their settings: 3x (1440 lines) with MSAA 4x and anisotropy 4x on a 3840x2160 screen, 180 (Predict), sharpening 40, 8,104 replacement textures.

**What the logs show:** Edo Town sends ~900 KB of GX a frame (33 hand-offs). The other stages in the same zip send 40-290 KB. Through about the first half of the match every present waited 17-36 ms for a swapchain image (`acquire` in `Presentation hitch`), and the presenter dropped 40-100 stale jobs a second. The controller lowered 2 inserted frames to 1 and went back to 2 after 2, 4 and 8 clean seconds. In the game's 10-second windows from frame 2,400 to 4,800 there were 72-557 late frames, it ran at 52-54 frames a second with no rollbacks, and it re-anchored 28 times. The sound skipped (`output queue over its target ... skipped`, 133 blocks dropped, ran dry 79 times). Bugaria Outskirts in the same room, and 13 earlier games on this PC (Cobalt, P+, Combo), had 0% late frames. The kernel log has NVIDIA memory-mapping errors (NVRM) at 00:04-00:11 that day, hours before these games, and none during them.

**Cause:** the GPU is overloaded on this stage at these settings. `report_presentation_health` (§23) never goes below one inserted frame, since its misses are normally inserted frames coming late for the screen. Here the presenter's queue overflowed at one inserted frame too, and nothing lowered the count further.

**Fix (recomp `brawlonline/windows-build` f84bd98, local; ships with the next EmissaryRecomp release):** if the presenter's queue overflowed (reason bit 8) in a quarter or more of a window's frames, that window may go below the floor, down to no inserted frames (60 pictures a second). As before, it moves one step per window, and the count comes back after clean windows, waiting twice as long after each reduction, up to ~30 s. Inserted frames that are only late or superseded still stop at one.

**Checked:** frame_interpolation.cpp compiles with the build's flags (-Wall clean). No game was built and no GPU-bound match was run. Whether 60 pictures a second is enough on that card for Edo Town at 3x MSAA 4x was not measured. If the game itself still waits on the GPU there (the `game` part of `[vi] slow frame` was 20-31 ms with `gx 0.00`), this fix is not enough; the blind spot noted in §23 (a GPU behind with presents on time) is still open. For the player, lowering the resolution (2x or 2.25x) or MSAA brings the load down.

## 67. After a driver reset on Direct3D 12 the game moved to Vulkan, and later froze (bug report #684, 2026-12-13)

**Report:** USA#67 (launcher 0.2.47, EmissaryRecomp v0.7.22, Windows 11 26300, i7-13700K, RTX 4070 driver 32.0.16.2147 = 621.47, Direct3D 12 by Automatic since Vulkan lost the device twice on this PC) gets long pauses every few games, then the in-game notice that the graphics driver reset. Updating and reinstalling the driver didn't help, and no other game does it.

**The resets:** `gpu-driver-events.txt` has the NVIDIA driver resetting on 12-10 (twice), 12-11 and 12-13 (three times): nvlddmkm 13 "Graphics SM Warp Exception ... MMU Fault" on several GPCs, then 153. It's the same fault, down to the ESR values (0x82x0017 / 0xf812b60 / 0x1104), as this player's #592/#603/#604, KUPP#693's #534 and DAN#115's #442. #442 had no EmissaryRecomp installed (Dolphin only, RTX 3060, Ryzen 5 5500), so the fault isn't specific to the recomp's rendering. A survey of every bug zip on prod finds MMU faults only on these PCs (plus #607, a GTX 1650 with other ESR values). What makes the GPU fault was not found. The recomp's frames before each reset look normal: a ~500 ms present, then `DXGI_ERROR_DEVICE_REMOVED` (0x887A0006) with no build-up.

**What we got wrong is what came after.** In all six of this player's D3D12 resets the game logged `Making a new graphics device on D3D12`, then `direct3d12 unsupported!`, and went on on Vulkan. That happened 0.1-3.4 s after the loss, and in #604 Vulkan then came up in 0.77 s, so the adapter was usable. The 14:26 reset's Vulkan run froze 30 minutes later, with the presenter inside nvoglv64 (a win32u wait called from SDL's Vulkan present) until the player killed it (exit cfffffff, hang dump `recomp-10292.dmp`). #534, #603 and #604 froze the same way after a D3D12 -> Vulkan recovery. A start-up crash (exit 1) in nvwgf2umx followed two minutes later (`recomp-10156.dmp`, read 0x1a8).

**Cause:** a process gets one D3D12 device per adapter, and a device stays alive while any object made on it does. While one is, `D3D12CreateDevice` on that adapter fails with `DXGI_ERROR_DEVICE_REMOVED`, and `D3D12_PrepareDriver` reports that as "unsupported". This was checked with a small program on an RTX 4070: it removed a device (`ID3D12Device5::RemoveDevice`) and released it while keeping one buffer. The next create failed with 0x887A0005. With the buffer released, the create worked. SDL's `D3D12_DestroyDevice` destroyed only its own pools. On a removed device `D3D12_Wait` returns before it cleans the submitted command buffers (when its fence can't be made or waited for), so their objects' reference counts never came down. The queues of objects waiting to be destroyed were then freed without destroying the objects in them. The objects the app still held stayed too, and so did fences it never gave back. §21's test hook removes the device in a way that lets `D3D12_Wait` finish, so it rebuilt on D3D12 most of the time and never showed this.

**Fix (recomp `brawlonline/windows-build` f3b6b8b, local; ships with the release after v0.7.23):**
- AuroraSDL3Patches.cmake: SDL keeps a table of every D3D12 object it makes (textures, buffers, samplers, graphics and compute pipelines, command buffers, fences, descriptor heaps; a thread-safe `SDL_HashTable` keyed by pointer, one renderer at a time). Destroying the device destroys whatever is still in it. First the command buffers still out are cleaned as finished ones, so their uniform buffers, heaps and fences go back to their pools. A reset of an allocator or list that fails on a removed device no longer stops that. Then the queued destroys run, then the app's own objects go, and after the pools, fences no pool had. On a removed device two `[sdl] D3D12: ...` lines in console.log say what went. Test hook: `WIICOMPILED_TEST_D3D12_WAIT_GIVES_UP=1` makes `D3D12_Wait` give up on a removed device.
- aurora.cpp `recover_lost_device`: after a loss on Direct3D 12, Direct3D 12 is tried again every 250 ms for up to 5 s before Vulkan, for a driver still in its reset (the Vulkan device took 4.2 s to make after #684's resets).

**Checked:** RTX 4070, Windows 11 22631. The v0.7.22 release with only SDL3.dll swapped played corpus replay 004 on Direct3D 12, with the device removed mid-match at 2,500, 4,000 or 8,000 submits and `D3D12_Wait` giving up:
- SDL with the earlier patches: "direct3d12 unsupported" and a Vulkan device, 3 of 3 runs.
- With the new patches: a Direct3D 12 device in 0.6-0.8 s, 4 of 4 runs (5 or 2 command buffers cleaned). Every replay played 6,558 of 6,558 frames in sync.
- Without the wait hook, both SDLs rebuild on Direct3D 12, 3 of 3 runs each.

aurora.cpp compiles with the build's flags, but the retry loop was not run (no engine build). No real driver reset was run, so it's unproven that a real reset fails the wait rather than leaving something else alive. The new log lines will show that in the next report. Whether a D3D12 rebuild avoids the later freeze is also unproven: the freezes so far all came after a move to Vulkan.

**For the player:** the resets themselves still look like the PC's side (the same MMU fault on PCs without the recomp). Things worth trying: the Studio driver or an older Game Ready one, and closing OBS (its Vulkan layer `graphics-hook64.dll` loads into the recomp's Vulkan device). On a 13th-generation Intel CPU, the latest BIOS (Intel's 0x12B+ microcode) is also worth installing. This PC's earlier impossible start-up crashes (#603, glslang) and today's nvwgf2umx crash at start also point at the hardware.

## 68. A stutter at a steady interval: the stage's song was read from a slow drive (bug report #691, 2026-12-13)

**Report:** USA#67 (launcher 0.2.48, EmissaryRecomp v0.7.23, Windows 11 26300, i7-13700K, RTX 4070, the PC from §67) has the game stutter at a repeated interval. They thought it was the GPU resetting. The disc image is `E:/Roms/Wii/-Brawl.iso`.

**What the logs show:** the driver resets in `gpu-driver-events.txt` that day were at 14:26, 15:47 and 18:47, none during the stuttering games. In the report's last game (Ranked G2, 20:03) the recomp's `[vi] slow frame` lines have `disc 120-450 ms in 1 reads` every second or two, and `gx 0.00`. The core log has 62 late frames (up to 406 ms), 52.6 frames a second, 31 re-anchors, the sound dropping and running dry (747 blocks dropped, ran dry 41 times), and the set ended for low match quality. The session's earlier games and the two earlier sessions had a few of these reads (17 and 4), some on CSS portraits (`MenSelchrFaceB*.brres`, 110-146 ms).

**Cause:** the reads are the stage's song, `sound/strm/U11.brstm` (`SDStreamOpen Failed` on P+'s SD card, so it comes from the disc). The game reads a song in pieces, and in the recomp every read runs on the one host thread the guest threads share (dvd.cpp `ReadHostFile`), so each piece holds the frame for as long as the drive takes. That is 100-450 ms on this E: drive, a hard disk or one kept busy. The read cache (§43) doesn't help. It fills its 1 GiB in disc order, and on Brawl's disc `effect/` (27 MB) and `fighter/` (665 MB) and the rest of the first 1,216 files use it up. `stage/` (653 MB) and `sound/` (314 songs, 1,128 MB, 0.04-8.4 MB each) are never in it.

**Fix (recomp `brawlonline/windows-build` 75b26db, local; ships with the next EmissaryRecomp release):** the second read in pieces of a file the cache hasn't got queues the whole file for a worker thread, up to 64 MiB a file. A song's two header reads at the stage's load are enough. Once it's in memory the file's later reads come from there. These files keep up to 256 MiB, the least recently read going first, and leave the preload's 2 GiB of free memory. A read that failed or was skipped for memory isn't tried again. Every platform but Android. console.log has up to 64 `[dvd] read whole: <file>, N KiB in N ms` lines.

**Checked:** built with rbuild.cmd. Played offline with the Rev 1 ISO as `dvd_root` and P+'s SD card: the menu's `000.brstm` was read whole 1 ms after its 320-byte header read, and the game ran on. Not tried: a slow drive, or a match, so the stage song case itself didn't run. A song's first pieces, before the worker has it, still come from the drive at the stage's load. Files the game reads in one go, such as the CSS portraits, still come from the drive each time they're read. Without an SD card the P+ codeset crashes at boot (guest 0x800264D8), the same on the released v0.7.23. For the player: moving the disc image to an SSD (the launcher's Settings disc) removes the waits now.

## 69. The present hold dropped from one frame to the next on a G-Sync screen (bug report #706, 2026-12-14)

**Report:** LUCA#19 again (#419, #428), launcher 0.2.48, EmissaryRecomp v0.7.23, Windows 11 26300, RTX 3060, Samsung Odyssey G40B 240 Hz with G-Sync. The flicker was better since the last update but came back after a minute or so. It was worse after changing the frame rate in game, especially at 60. Their v0.7.23 log: Exclusive at 239.76 Hz (correct), Interpolate 120, MSAA 8, D3D12. The screen was detected as following the frames, with no flips back and no slot reductions, in about 80 s of Training in the waiting room with one slow frame over 20 ms.

**Cause:** since #428 every live frame on such a screen is held to its due time plus the present hold (§23): the 99th percentile of the last 120 arrivals, at most 8 ms. That is the third latest arrival of the last two seconds. When one of those leaves the window, the hold drops at once, by up to several ms after a late frame or a hitch. The next frame then comes that much early, and with Interpolate its inserted frame as little as 1-4 ms after the picture before. On a screen that follows the frames each refresh lasts as long as the gap before the next picture, so that is a short refresh, shown brighter or darker, several times a second in a busy match. Standalone on the menus (no core, so nothing held) the gaps were even to 0.07 ms. With the core and VRR forced, an offline match's hold swung between ~8 ms and ~1 ms.

**Fix (recomp `brawlonline/windows-build` 006794c, local; ships with the next EmissaryRecomp release):** `aurora.cpp` `PresentHold::vrr_offset`. While DisplayRefresh says the screen follows the frames, the hold rises at once but falls by at most 0.05 ms a frame (8 ms back to 1 ms in about 2.3 s). Fixed-rate and undetected screens keep the plain percentile. `AURORA_VRR_HOLD_FALL_US` sets the fall for A/B runs (0 = the old hold). The cost is up to a few ms more hold for the seconds after a hitch.

**Checked:** this PC's screens refresh at a fixed rate, so a scratch harness test forced VRR on in the running exe (DisplayRefresh's state and Aurora's flag written in memory, its own judging stopped). It played an offline P+ match (2 Marios with random inputs, D3D12, MSAA 8), old exe vs this, every present logged (`AURORA_PRESENT_LOG`).
- Interpolate 120, 240 s: gap-to-gap changes over 2 ms 3.0/s -> 0.6/s, gaps under 5 ms 0.55/s -> 0.05/s. In calm stretches (over 3 s after any 20 ms gap): changes over 2 ms 1.3/s -> 0.6/s, over 3 ms 0.6/s -> 0.2/s. Changes of 0.5-1 ms were about the same.
- 60 FPS (Interpolate off), 180 s: changes over 2 ms 3.7/s -> 1.8/s over the whole match, but no difference in calm stretches (1.0/s vs 1.2/s). What's left there is single frames later than the hold (a 19 ms gap, then a 14 ms one), from host stalls on this PC, which no hold short of the 8 ms cap hides.

Hitches differed between the runs (18 vs 1 at 120), so the whole-match numbers are partly that; the calm ones are the fairer comparison. Not seen on a real G-Sync screen. The 60 FPS case and the frame rate change in game are not explained by this.

## 70. 3DS Outlines, around playable characters only (GitHub PR #45, 2026-12-14)

kalomaze's PR #45 draws each opaque skinned draw a second time as a shell: expanded along its normals, culled the other way, pushed back in depth, in a dark tint of the model's own colour (aurora `gfx/outline.*`, `outline_pipeline_config`). It is merged into brawlonline/windows-build as 11822ba (its commit unchanged, merge f651b9a, fixes 100ec45). Options > FUN (a new tab after CONTROLS) > 3DS Outlines: OFF (default), THIN, THICK. The CRT filter moved to that tab too. Config `[video] outlines = 0|1|2`.

Changes to the PR:
- Characters only. As submitted, every opaque skinned model got a shell, so Smashville's villagers did too. Now the native model draw hook (`g3d_native.cpp`) checks each model against the Fighter tasks' models and marks a character's draws with `GX_LOAD_AURORA_OUTLINE_SCOPE`. Only draws inside that mark get a shell. Fighters come from g_taskScheduler's render lists (category 0xA), then +0x60 accesser, +0xD8 enumeration, +0x04 model module, whose ScnMdls hold the MDL0 at +0xE8. The model module's shadow model at +0xB4 ("Fit<Name>Shd") is skipped. This is Brawl's own code in every build, so mods' characters are found too, with no name list. With G3D_NATIVE=0 nothing is outlined. G3D_OUTLINE_LOG=1 logs the models found.
- Game & Watch's border. P+ draws his border in the port's colour with blended or no-depth-write materials (`BrdGameWatch`, `BrdZOffGameWatch`, z mode 0x07). The shell drawn after his body covered it. A character model's run of draws (`DrawData::hullGroup`) now has all its shells drawn before the run. Opaque parts look the same, since depth decides, and what the model draws over itself stays on top.
- No pipeline cache version bump. The shell's flag took a zero padding bit and other draws' shaders are unchanged, so version 21 only discarded every player's cache once.

Measured on the RTX 4070: replay 004 unthrottled at 4x + MSAA 4 (GPU-bound, ~320 fps) and at 1x, Off and Thick within run-to-run noise. Ten replays (P+, Cobalt, Combo Mode, REX 4P, vBrawl) at Thin and Thick were in sync, which is expected since only drawing changes. Direct3D 12 matches Vulkan. Not checked: macOS/Metal, Linux, a weak GPU, switching mid-match, Ice Climbers, Pokemon Trainer's switch, Kirby's copy hats.

## 71. A GameCube adapter under Steam: SDL ignored it (bug report #709, 2026-12-14)

A Steam Deck player (SteamOS Game Mode, the launcher as a non-Steam shortcut) had an Input Integrity Lossless adapter in Wii U mode with a Phob. Dolphin read it. In the recomp only the Deck's own controls showed (`[pad] controllers: P1=#SettingsController_SteamController`).

- Cause. Steam gives the games it starts `SDL_GAMECONTROLLER_IGNORE_DEVICES`, a list of the controllers it may wrap, and the adapter (057e:0337) is on it. SDL's HIDAPI found the adapter but gave it no driver: `Added HIDAPI device 'Input Integrity Lossless adapter [WiiU/NS]' VID 0x057e, PID 0x0337 ... driver = NONE (DISABLED)` (SDL_hidapijoystick.c HIDAPI_GetDeviceDriver -> SDL_ShouldIgnoreJoystick). The ports on Dolphin's default SIDevice 12 are the recomp's own SDL reading (section 15), so they read nothing. Dolphin opens the adapter over libusb, past SDL's lists, so it worked there in the same Steam session.
- Fix, recomp 36bf2a7 (brawlonline/windows-build). aurora `input::initialize` takes 0x057e/0x0337 off that list before SDL_Init, and adds it to `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` when Steam set that allow list without it. Both are written as `SDL_HINT_OVERRIDE` hints, since the environment wins over a normal hint. Other devices on the lists stay ignored. console.log says `SDL_GAMECONTROLLER_IGNORE_DEVICES (set by Steam) listed the GameCube adapter: taken off, the game reads it itself`.
- Checked: the list rewrite over this build's SDL3 (inline and `@file` lists, an allow list, no variable). Not checked: a real adapter under Steam, since there is no Steam Deck here. If Steam Input itself wraps the adapter's controllers, SDL now opens the adapter too, as Dolphin does, and Steam's virtual pad for it may sit on a port with no input. On Linux the stick values are raw (section 15) only if the release's SDL is the vendored, patched one.

## 72. A Ranked game lost to a 13 s stop: the engine's code came from a stalling disk (bug report #717, 2026-12-14)

A player on Windows 10 (i5-7500, 32 GB) was dropped from a Ranked game against a Dolphin player three minutes in and lost 66.8 points. Their network was fine.

- What the logs show. At 19:58:18 the game's thread stopped for 13 s. The core's loop watch found it at the first instruction of a translated function (engine_usa.dll `func_808E7EA4`), with 16 ms of processor time in 1.1 s and the PC's processors 21% busy: it was waiting for that code to come in from disk. Later it waited in `fprintf(stderr)` from `PpcInterpreter::NoteNewEntry` for stderr's lock. Nothing polled GekkoNet meanwhile, so the Dolphin player's game dropped this one after its silence. mm saw the player's game go silent from 00:58:18 to 00:58:27 UTC (`ranked_net_events`), and accounts scored the set as abandoned by them (`connection lost`). The disk itself was stalling: the launcher ran nothing for 8.9 s at 19:55:11, and the core's Rooms thread (below) stalled three times that evening.
- Cause 1, ours: since the engine split (section 26) the translated game is in engine_usa.dll (209 MB), while WiiCompiled.exe is a 0.2 MB loader. The start-up prefetch (brawl-online-core.md §10, recomp f80dda8), which reads the game's code into memory so a match never waits for the disk, still read only the executable: every v0.7.23 console.log says `executable image: 0 MiB, 51 pages`. So the first run of a move in a match read its code from disk.
- Cause 2, ours: console.log is written by the transcript's pipe readers themselves, from 8 KB pipes. When a write to the file is held up, the pipe fills and every thread that prints stops, the game's thread included.
- Fix, recomp 94812c9 (brawlonline/windows-build). The prefetch reads its own module (the engine) first, then the executable, and logs `executable image: engine_usa.dll 192 MiB, 49303 pages in memory after 438 ms` (a release-layout build here, from an SSD). The pipe readers only queue what they read (up to 16 MiB, more dropped and noted in the file), and a writer thread writes console.log.
- Still open: the core's Rooms thread services the mm connection and also reads and writes the launcher's files (status, requests, chat, ranked) every tick. When a file call waits for a stalled disk, mm hears nothing and closes the connection after its ENet timeout of 5 s. That happened at 00:55:10, 00:57:02 and 00:58:18 UTC in this set, while the game ran fine the first two times (the client noticed 10-18 s later: `Rooms: connection down`). mm records those as silences on the player's own connection, which count against them in a Ranked set (common::ranked TROUBLE_*). Not changed here.
- Not checked: a disk that stalls on cue, and a PC short of memory (the engine's pages can still be trimmed).

## 73. Vulkan refused the swapchain, then the start crashed: section 40's mark was already gone (bug report #761, 2026-12-16)

Bug report #761 (HERO#882, launcher 0.2.49, v0.7.24, Windows 10 19045, i9-9900K, RTX 5070 driver 621.14): the launcher
said exit 0x1 at every EmissaryRecomp start, five times in two minutes, while Dolphin played. Each console.log ends at
"Failed to claim the window for the GPU device: vkCreateSwapchainKHR VK_ERROR_INITIALIZATION_FAILED", then
"FATAL native Windows exception, 0xC0000005, read at 0xFB0", at the same instruction each time. No "Graphics device:
... on direct3d12" line came first. The game's other DLLs were OBS's hook, Overwolf's Vulkan layer and HudSight's
PlayClaw Vulkan layer (`playclawvk64.dll`). Section 40's #514 had a HudSight layer too, and #425's swapchain was
refused with Overwolf's layer in the game. The crash's address lies in none of the listed DLLs.

The refused swapchain is section 30's failed start. Automatic cleared section 40's `vulkan-start.txt` mark as soon as
`gpu::initialize` failed, and only then shut the failed Vulkan device down and started Direct3D 12. The crash came
there, with no mark left, so the next start went through Vulkan again. Fixed in recomp windows-build 587a110 (aurora
`aurora.cpp`): a failed start keeps the mark through the device's shutdown and the next backend's start, up to the
first picture. The mark is cleared when no backend starts at all. A crash anywhere before the first picture, once
Automatic began Vulkan, now sends the next start to Direct3D 12 (section 40's "Vulkan closed the game before its first
picture last time"). This player sees one more crash, then plays on Direct3D 12. The FATAL report (runtime
`main.cpp`) now also gives `module: <file> +0x<offset>`, the program file the instruction is in, so the next report
of this kind names the DLL.

Test hook `AURORA_TEST_VULKAN_START_CRASHES=2`, with `AURORA_TEST_VULKAN_SWAPCHAIN_FAILS=1`: a write to address 0
right after the failed Vulkan start. Checked on a private build (RTX 4070, with OBS's, Overwolf's and RivaTuner's
layers). With both hooks: exit 1, console.log ends as the report's does plus a module line, and the mark stays. The next
start in that folder moves to Direct3D 12 and runs. With the swapchain hook alone: Direct3D 12 in that run,
remembered, and the mark gone after the first picture. A clean folder stays on Vulkan with no mark. Not checked: the
player's PC or HudSight. Takes the next EmissaryRecomp release; until then `graphics_api = "direct3d12"` under
`[video]` in `<netplay>/emissary-recomp/UserData/Config.toml` (section 40) gets the player in.

## 74. A 16 s freeze as game 2 started: closing collect.vff waited for the drive (bug report #768, 2026-12-16)

Bug report #768 (REIN#636, launcher 0.2.49, v0.7.24, Windows 10 19045, i5-7500): a Ranked vBrawl set. Game 1 was
won. After both players locked in for game 2, the window froze. The player closed it while Not responding (launcher:
exit 0xCFFFFFFF), and the set ended ABANDONED on their side (voided 2026-12-17 with `pp-admin ranked void`). That
run's console.log has two hang watch stops (section 12) of about 16 s, both with the same window-thread stack. The
hang dump's game thread returns to `CommitAndCloseFd`+0x2E7, the instruction after its `_commit` (FlushFileBuffers),
under `NANDClose_HLE`. Both times NANDClose had just closed `collect.vff` after a mode-3 (read/write) open with only
NANDReads. Brawl's VFF library opens that file read/write for every access: the run had 23 mode-3 opens, most of them
with no NANDWrite. Each close flushed the file to the drive on the game's thread. On that PC two of those flushes took
16 s, the second as game 2 loaded.

Fixed in recomp windows-build 1d330a6 (runtime `hle/storage`): `FileHandle::written` is set by NANDWrite (and
NANDWriteAsync), by the ISFS write and by a NANDOpen that created the file. `CommitAndCloseFd` flushes only safe-open
shadows (as before) and written handles. A handle that only read closes without a flush, since nothing on disk changed.
Checked: the changed files compile with the build's flags; the dump's return address was matched to v0.7.24's
`engine_usa.dll`. Not run in a match or on the player's PC. Takes the next EmissaryRecomp release.

## 75. A clean close before the first picture pinned Automatic to Direct3D 12 (bug reports #791 and #793, 2026-12-17)

Bug reports #791 (YOI#294) and #793 (VES#853), launcher 0.2.57, v0.7.27, same evening, same pair: the game froze in
friendly play, and finally both were sent back to character select. The freezes were on YOI#294's side (RTX 3080,
driver 621.40, Windows 11 26300). Its first v0.7.27 start ended cleanly (exit 0) seven seconds in, before its first
picture, so section 73's `vulkan-start.txt` stayed. The next start read it as Vulkan taking the game down and wrote
`automatic-graphics-api.txt` = direct3d12. Seven minutes later the first NVIDIA reset came: `nvlddmkm` 13 "Graphics
SM Warp Exception ... MMU Fault", DXGI_ERROR_DEVICE_REMOVED. The game lost its device 6 times in two hours. Each rebuild
(section 20) froze both players for about 4.5 s, and the 4th loss closed the game (VES#853 saw the disconnect). That
PC's System log shows no driver reset in the 14 days before, on Vulkan. Across prod's last 250 bug zips, repeated
MMU-fault resets show up only on NVIDIA with the recomp on Direct3D 12 (4 players, 13 of 29 such zips). The 55 NVIDIA
Vulkan zips have 1 stray event. That doesn't prove Direct3D 12 causes the resets, since pinned PCs are the ones whose
Vulkan had trouble. But this PC had none.

Cause: the runtime's clean exits never removed the mark. A window close (by the player or the launcher's Stop) ends
with TerminateProcess in `ExitForAuroraWindowClose`, the netplay restart does too, and `std::exit` never reaches
aurora's shutdown. Fixed in recomp windows-build ea3003e: `aurora_forget_vulkan_start()` clears this process's own
mark. It runs in `ExitForAuroraWindowClose`, `RestartProcess`, and `AtExitHandler` when an exit code of 0 was set.
Crashes keep the mark (their handlers report the error first), and so does an exit with no code set. Players already
pinned stay pinned, since the file doesn't say why it was written. For one player, choose Vulkan in the Graphics API
row, or delete `<netplay>/emissary-recomp/UserData/automatic-graphics-api.txt`. Checked: the changed files compile
with the build's flags. Not built or run. Takes the next EmissaryRecomp release.

## 76. The overlay drawn at half size on a 4K screen (bug report #798, 2026-12-17)

Bug report #798 (ION#370), launcher 0.2.57, Windows 11 on a 4K monitor: in the recomp the ping, the chat and a
replay's controls were too small to read, while Dolphin drew them fine. `CoreUiDraw` (brawl_online_ui.cpp) drew the
core's UI at scale 1 in the window's coordinates, taking them for points with the framebuffer scale applied when drawn.
That is so on a Retina Mac, but on Windows SDL's window coordinates are pixels, so at 200 % the overlay was half the
size Dolphin gives it (its scale is the screen's DPI scale, `OnScreenUI::SetScale`). Fixed in recomp windows-build
25f732d: new `aurora_get_display_scale()` (SDL_GetWindowDisplayScale), and the overlay's scale is that over ImGui's
framebuffer scale, clamped to 1..4: 2 on Windows at 200 %, 1.25 at 125 %, still 1 on a Mac and at 100 %. It goes to
`SetStyle`, the three `Display` calls, and stands in for `DisplayFramebufferScale` while the overlay draws, as in
Dolphin. The runtime's own menus already scale with the window's height. Checked: the changed files compile with the
build's flags. Not run on a HiDPI screen. Takes the next EmissaryRecomp release.

## 77. The close after a 4th lost device hung instead of exiting 0x4C (bug report #824, 2026-12-18)

Bug report #824 (KOTA#407, launcher 0.2.58, v0.7.28, Windows 11, i5-1235U with Intel Iris Xe, driver 32.0.101.7085):
Emissary didn't work. The player's last run was on Direct3D 12 at 1x. Their two runs before it that evening were on
Vulkan and lost no device. On Direct3D 12 it lost the device (DXGI_ERROR_DEVICE_REMOVED at a present) four times, each
1-2 s into character select after a match (2nd, 3rd, 4th and 6th game of the room). The first three rebuilds (section
20) worked. The 4th logged "lost again after 3 new devices: closing the game", but the window then stopped answering
(hang watch, section 12). The player closed it, exit 0xCFFFFFFF, and the launcher showed "stopped responding" instead
of the graphics-driver message for 0x4C.

Cause: in the hang dump, the game thread waits in `GXDrawDone` > `gx::worker::sync` > `run_items` >
`wait_for_frame_worker_sealed`. The frame worker waits in its cycle, right after `seal_frame`, for `stop` or
`prepareAllowed`. `end_frame` had cleared `sealed`, and only `begin_frame` (past its device-lost returns) or
`stop_frame_worker` lets the worker prepare the next frame and seal. Once `close_for_lost_device` was set,
`begin_frame` returned false before that, so the worker waited for good. The game thread never returned to the
window's events, where the quit `close_for_lost_device` pushed would end the run (the wait's callback runs only guest
timing). Fixed in recomp windows-build 35fa888: `begin_frame` stops the frame worker whenever the game is closing for
a lost device, as `recover_lost_device` does before a rebuild. That includes the call whose recovery just gave up.
Checked: aurora.cpp compiles with the build's flags, and the dump's addresses match v0.7.28's `engine_usa.dll`. v0.7.28
with `AURORA_TEST_DEVICE_LOST_AFTER_SUBMITS` 600 and 3000 and `AURORA_TEST_DEVICE_LOST_TIMES=4` on Direct3D 12 closed
with 0x4C both times. There the 4th loss came during boot, before a `GXDrawDone` with queued work, so that run does not
reach the hang. Not built or run with the change. Takes the next EmissaryRecomp release.

Not found: why that Intel driver removed the device at character select on Direct3D 12 (no Intel GPU here to try).
Its Vulkan runs played 3 matches each with no loss, so on that PC Vulkan (or Automatic) is the setting to use.

## 78. Every Wolf blaster shot re-made its textures (bug report #825, 2026-12-18)

Bug report #825 (SK#101, launcher 0.2.58, v0.7.28, Windows 11, Ryzen 9 5950X with a GeForce RTX 2080 SUPER): the game
stuttered after each Wolf laser. The player played P+ offline on Direct3D 12 (Automatic, pinned there because Vulkan
had failed on that PC before, section 75) at 2.25x with MSAA 4x. In the match with Wolf, each of the 123 shots logged
a slow frame with `end_frame` at 35-110 ms (the slow-frame log hit its 30 a minute cap).

Cause: each shot re-created about 22 static textures, the blaster's 256x256, 128x64, 64x64 and smaller images, most
with mips. The game flushes or stores the cache over their RAM, the runtime's `MarkTexObjsDirtyForRange` marks the
texture object for upload, and `GXInitTexObjData` bumps its `texDataVersion`, though the bytes are the same.
`texDataVersion` was part of Aurora's static source cache key, so every shot missed and made new GPU textures. On
Direct3D 12 each mip upload gets its own transfer buffer and submit, so that cost 30-80 ms on the GX thread; on Vulkan
here ~7 ms. The missed entries also piled up past the cache's 512 purge, which drops every texture not bound at that
moment. Fixed in recomp windows-build 33175b4: the static and static palette source caches are keyed without the
version. An entry keeps the version its bytes were last proved at, and a new version must match the entry's digest
before the entry is used. Checked with a private build on an RTX 4070 with Direct3D 12 (Wolf against Meta Knight, B
about once a second): 13 shots after a first stretch of shooting stalled at every shot on v0.7.28 and with the old
key, none with the change (1 new texture instead of 287). On Vulkan, 12 slow frames in 13 shots became 1, then none.
Not checked on the player's PC. Takes the next EmissaryRecomp release.

## 79. R+'s Roxas loaded past MEM2, where Dolphin reads 0 (bug report #838, 2026-12-18)

Bug report #838 (KORI#220, launcher 0.2.58, v0.7.28, Windows 11, R+ room): Roxas often crashed the game. The player had
sat out and watched two games of Black Knight against Roxas. Both times the players' own game ended in a disconnect
(304 and 1,124 frames in), and the spectator's recomp crashed at the same place: guest pc 0x8072BC74 (lr 0x8018CFE4),
a translated load through r5 = 0xD53EA989, the same value both times (the report's console.log files, minidumps
recomp-436 and recomp-23652; #837 is the same player's report of the same crash).

Cause: 0xD53EA989 is in MEM2's uncached view but 85 MiB into it, past MEM2's 80 MiB of banks (`guest_memory_map.h`).
Dolphin's MMU reads 0 there (`MMU.cpp` `ReadFromHardware`, "Unable to resolve read address", a panic Brawl Online
never shows). Sections 48 and 63 made the loads that no BAT maps read 0 (0xA, 0xB, 0xE and 0xF past the locked cache,
below 0x80000000), but the views a BAT maps (0x8, 0x9, 0xC, 0xD) still had three unbacked holes in the lean window:
0x08000000-0x0C000000 past MEM1's four copies, 0x0E000000-0x10000000 past the MMIO window, and 0x15000000-0x20000000
past MEM2. A load there ended the process.

Fixed in recomp windows-build f3fe924: `BackLeanHoles` (`memory.cpp`) maps every hole at start-up as read-only views
of one 8 MiB object of zeros, in the window and each of its aliases: 272 MiB of address space for 8 MiB of memory. The
loads themselves are unchanged, so no engine gets slower. Stores there still take the checked path. `jit_mem_tests`
"unmapped loads" covers 0x88000000, 0xCE000000, 0x9F000000 and 0xD53EA988/9 in the interpreter, the JIT and the
translated helpers. A hand build passed every stage (125,621 cases, also with `BRAWL_LEAN_STORE_VIEW=0` and
`BRAWL_LEAN_ALIAS=0`); the old `memory.cpp` segfaults in that stage. Not checked in a full game build, on Linux or
macOS, or with Roxas in a match (no replay of those games). Takes the next EmissaryRecomp release.

## 80. L or R bound to an analog trigger lost the trigger's travel (board card, 2026-12-18)

**Report:** a player on v0.7.28 (Discord #support, no bug report) found the recomp took the analog triggers only when fully pressed, where Dolphin takes a partial press. Which controller and bindings they had is not known.

**Cause** (aurora `lib/dolphin/pad/pad.cpp`, `read_pads`): on a pad that isn't a GameCube controller, anything bound to L or R (an F10 > Controls rebind, the shared `[controller]` lines) made the trigger's analog value follow the binding's digital state: 255 while down, 0 otherwise. That's right for a button (L moved to LB must not leave LT shielding), but pulling a trigger in a rebind binds it as an axis button ("Left trigger (LT / L2)", digital at 50% unless the threshold slider moved). So a bound trigger read nothing below its threshold and a full pull past it, and P+'s light shield never happened.

**Fix** (recomp `brawlonline/windows-build` 3a098de, local, staging not rebuilt): each L / R binding gives its own travel (`binding_trigger_travel`): an axis binding gives its axis on the bound side, a button gives all or nothing. The threshold still sets only the digital L / R. Unbound triggers, GameCube controllers (raw adapter axes) and the NSO GameCube controller read as before.

**Checked:** a test exe with an SDL virtual Xbox pad, linking the changed `pad.cpp` against the recomp build's aurora and SDL libraries. L bound to LT at 50% and R to RT at 80%: a quarter pull reads 62 / 62 with no digital, 73% reads 187 / 187 with digital L only, full pulls read 255 and both digitals, L on LB ignores LT. The old `pad.cpp` in the same test reads 0 / 0 at a quarter pull and 255 / 0 at 73%. Not built into the game and not run with a real controller.

## 81. Closing the window lost the name tag just made on a character select (board card, 2026-12-18)

**Report:** players on EmissaryRecomp (P+, R+ and the other mods) found their name tags gone every time they started the game again.

**Cause:** Brawl writes a tag made on a CSS (the tag list's New entry, its name keyboard) to `autosv0/1.bin` only when the CSS is left, or as the game shuts down. Brawl's power callback (`gfShutdownManager::PowerOffCallback`, 0x80030388) only sets `m_powerOff` (bit 0x20 of `g_gfShutdownManager`'s first byte, 0x80495390). `gfShutdownManager::update` then runs a `gmSysSave` task (the save), stops the motors, and calls `gfApplication::reset` and `OSShutdownSystem` (decomp `sora/gf/gf_shutdown_manager.cpp`). Dolphin's Stop presses the power button unless a whole-machine session, a Brawl lobby or a replay is on (DolphinQt `MainWindow::RequestStop`), so the tag is saved. The recomp's close (the window's X, the options menu's Quit, the exit prompt) went straight to `ExitForAuroraWindowClose` and `TerminateProcess`. Its STM is stubbed, so the game never heard a power button, and a tag made on an online CSS and then closed there was never written. The launcher already shares the netplay Dolphin's save with the recomp (§8.2 table, a junction), and writes through it work. Only the close differed.

**Fix** (recomp `brawlonline/windows-build`, runtime `hle/os/os_reset.cpp` `GameShutdown`): the first close does what the power callback does. It sets `m_powerOff`, but only when `PowerOffCallback`'s code is Brawl's (the layout check), the manager's update runs (`unkC`, `unkD`) and no reset is already under way. The game then writes its save, and `gfApplication::reset` (only the shutdown update calls it, right after the save) closes the window as before: the core stopped, the SD card written back, exit code 0. `reset`'s own steps (VISetBlack, VIFlush, two VIWaitForRetrace) never returned in the recomp; the first build waited there until its 8 s limit. `OSShutdownSystem` and `OSReturnToMenu` close the window the same way. The close is at once, as before, during a match's session or a replay (`BrawlOnlineCore::InSession`: the core's lobby active, the core driving the loop, or a playback; Dolphin's rule), while the game is still booting, at a second close, and 8 s after the first if the game has not finished. The launcher's own Stop still ends the process, as it does Dolphin's.

**Checked** with the harness (`harness/tests/test_tag_kept_on_close.py`, a recomp on Direct's CSS makes the tag "ＡＤ" with the tag list's New entry and the keyboard, then its window gets WM_CLOSE). On the released v0.7.28 the tag was in memory but not in `autosv0.bin`, and the process ended 0.2 s after the close with no tag saved. On a private build of this change the tag is in `autosv0.bin`, and the process ends with code 0 0.5 s after the close; the log shows the power button, then `gfApplication::reset`. Closing a recomp's window mid-game in Ranked (`test_online_ranked.py::test_ranked_has_no_pause_and_closing_abandons[x]`, two recomps) still closes at once ("closing at once (a match's session or a replay is on)") and the set is abandoned, as before: passes. Not checked: Linux, macOS, Wii Remote players, Project Punch's card writes on this path, a close on the boot screens.

## 82. Fighter outlines refined (GitHub PR #47, 2026-12-18)

kalomaze's PR #47 (head 3bbd0b3, one commit on v0.7.28) replaces §70's shells with outlines built from the 3DS game's own edge rules: width that follows the character's distance from the camera, the edge colour baked from each material's texture and vertex colour, metal and team-battle widths, Game & Watch's flat material, and normals rebuilt across mesh seams (`gfx/edge_mesh.hpp`, `gfx/outline_*.hpp`, `runtime/src/hle/fighter_outline.cpp`). A shell is masked by a stencil the character's body writes, so the depth buffer is now depth + stencil (D32_FLOAT_S8_UINT, else D24_UNORM_S8_UINT) for every player. Characters are found at Brawl's scene-model draw calls (0x801AE668, 0x801B21E8, 0x801B1F50, 0x801B2078, as `MKW_NATIVE_BODY`s): the model is its model module's main model and its owner is a Fighter task (§70's render-list search is gone). Options > FUN > 3DS Outlines is now OFF / THIN / THICK / THICKEST (config `[video] outlines = 0..3`; all are the 3DS style, §70's classic shells are no longer offered), and a "3DS Outline Profile" row (17 profiles from the 3DS stages, `[video] outline_3ds_profile`) shows while outlines are on. Merged into recomp brawlonline/windows-build as 17d995c (PR merge d29fdc6, fixes 80dc5c3).

Changes to the PR:
- NVIDIA Vulkan crash. As submitted, 3 of 6 P+ corpus replays and a Cobalt replay closed seconds into the match with outlines on (nvoglv64.dll +0xEDBB73, read at 0xF0, in `outline::render_hull`). The shell's vertex shader declares every texture slot, but a draw that samples no texture (Game & Watch) has no bind group, so nothing was bound to the vertex stage, and SDL's Vulkan backend clears those bindings after each render pass: null descriptors. Such a draw now binds the empty textures.
- No pipeline cache version bump. The PR moved `GXPipelineConfigVersion` 20 -> 31 for a new `PipelineConfig::outlineMask`. `ShaderConfig::outlineHull = 3` now marks the stencil-writing body instead, so the struct keeps its size and players keep their saved pipeline lists (the stencil format still makes drivers rebuild their own caches once, prewarmed at boot).

Measured on the 9800X3D + RTX 4070: 6 P+ replays, Combo Mode, REX (4P teams) and vBrawl in sync at Thin, Thick and Thickest (the 12-10 Cobalt replay desyncs at frame 1324 with outlines off too, since it predates Cobalt 1.35.2). Direct3D 12 = Vulkan (max diff 2/255). Outlines cost CPU on the GX thread, with outlines on only: it was busy 1.0 ms a frame Off vs 3.3-4.4 ms at Thick in the REX 4P replay, and 0.4 vs 1.3 ms in a 1v1. Unthrottled, the 4P replay took 40-44 s Off vs 80 s at Thick, and the 1v1 11.2 vs 15-16 s. The cost is the per-frame CPU work for each outlined draw: each vertex's rebuilt normal is looked up again and pushed, and character draws are no longer merged. Hashing the arrays once a frame instead of once per display list changed nothing (tried, not kept). Fine at 60 fps on a desktop, but it is a lot for a handheld at 4 players. Not checked: macOS / Metal, Linux, AMD or Intel GPUs, toggling mid-match.

Turning outlines off mid-match crashed the game on NVIDIA in v0.7.29 (bug report #842, GTX 1080 Ti; the same on the RTX 4070, after cycling profiles and pressing right on THICKEST, which wraps to OFF): nvoglv64.dll read at 0xF0 from `outline::render_hull` > `gx::render` on the frame worker, the signature of the untextured-character crash above. Each draw's shell pipeline is picked on the GX thread when the draw is recorded (`handle_draw_unmerged`, `cached_pipeline_state`), but the frame worker encodes the sealed frame later, and `render_hull` checked the option's live value (`three_ds_on()`). A frame recorded with 3DS shells and encoded after the switch to OFF took the classic-shell path: no vertex textures bound, the 3DS shell pipeline drawn anyway. Now the draw carries the kind of shell its `hullPipeline` is (`outline::DrawState::threeDS`, from `CachedPipelineState::hullThreeDS`; metal and flat shells are always 3DS), `render_hull` binds and pushes by it, and a shell recorded for the other setting is skipped (one frame without outlines at the switch). The GX thread also reads the option once a draw now, so a switch can't land between choosing the shell and recording its kind. Recomp brawlonline/windows-build 027fd47 (after v0.7.29). Checked with a test-only hook flipping THICKEST / OFF every 5 frames in replays: the old behaviour crashed 2/2 about 5 s in with the players' signature (nvoglv64 +0xEDBB73 read 0xF0), the fix played 4 P+ replays (014, 024, and 004 / 009 with Game & Watch) to the end in sync; without toggling, THICKEST frames are pixel-identical to the merge's.

Outlines with frame interpolation on held a mid-range PC to 60 fps, 56 while moving (bug report #848, Ryzen 5 5500 + RTX 3050, interpolation 180): the GX thread was busy 13.5-14.3 ms a frame with outlines on against 1.5 ms off, and the game thread waited ~7.7 ms of each frame for it. The cost measured above (3.3-4.4 ms in REX 4P) was with interpolation off. An outlined draw carries one rebuilt normal per vertex in its own storage range, so `process()` never merged outlined draws; only a compiled run (`submit_compiled_draw_list`) merged its strips with the run's normals. Frame interpolation turns the compiled path off, so with it on every strip of every fighter was its own draw, each paying interpolation's per-draw work (`draw_geometry_signature`, `build_uniform`'s interpolated samples, `record_interpolation_draw`) and its own shell draw on the frame worker. Now `handle_draw` opens an outlined draw with the normals of the draw commands right after it in the same list (`outline_run_normals`: same vertex format, only NOPs between, whole primitives, up to 65536 vertices) and merges those into it (`OutlineRun`). `submit_compiled_draw_list` also opens its `OutlineShapeScope` only for a list it draws, so a list handed on to `process_display_list` no longer hashes its arrays twice. On the 9800X3D + RTX 4070 (P+ replay 004, Thick, interpolation 180 Predict, real speed) the GX thread went from 4.8-7.3 ms a frame to 1.7-2.4 ms (outlines off: 0.7-1.9 ms). The replay stays in sync, and with every list forced through `process()` (`AURORA_NO_COMPILED_DRAWS=1`) at THICKEST, game frames 900, 2300, 3100 and 4500 are byte-identical to before. Recomp 76f2b16, in brawlonline/windows-build since 49d1535. `runtime/tests/outline_render_tests.cpp` (`MKW_OUTLINE_GPU_TESTS`) failed at its first check on Windows: see below.

kalomaze's PR #48 (c6fd5c2, merged as c3cd533, in windows-build with the fix since 49d1535) fixes a different cost: v0.7.29 gave every player a depth + stencil target, stencil loads and stores in every pass and the outline pass encoder, even with outlines off. With it, outlines off use a D32_FLOAT target and skip all of that, as before PR #47; outline style changes apply at the frame boundary together with the depth target, and each sealed frame keeps the style it was recorded with (`ctx.outlineStyle`). The merge keeps 027fd47's shell kind per draw, and `render_hull` now skips a shell whose kind differs from the frame's style instead of the live option. On the RTX 4070, outlines off cost the same before PR #47 and in v0.7.29 (GX thread 0.35-0.40 ms, 4K replay 16-17 s), so PR #48's saving is GPU bandwidth on weaker GPUs, not measured here. Checked with both on the branch: outlines-off frames 900 / 2300 / 4500 byte-identical to the build before PR #47, THICKEST frames identical to 76f2b16's, and the test-only hook (THICKEST / OFF every 5 frames, each switch a new depth target) played 004, 009, 014 and 024 to the end in sync with 1,372-2,291 switches each (978-1,634 every 7 frames with interpolation 180).

Against the build before PR #47 (1780c79; P+ replay 004 at real speed on the 9800X3D + RTX 4070, GX thread busy a frame, median of the run's stats lines), outlines off cost the same as before: 0.40 ms with interpolation off and 0.85 ms at 180. The old outlines (Thin / Thick) cost the GX thread nothing (0.39 / 0.84 ms), while 49d1535's 3DS outlines still cost 1.31 ms at Thick with interpolation off and 2.04 ms at 180. Two thirds of that was `append_outline_normals`: for every vertex of every outlined draw, decoding its position and normal and finding it in the shape's welded edge mesh (a hash map lookup), every frame, though a fighter's lists come back unchanged. `s_outlineNormalCache` keeps a draw's normals by the shape's key (`OutlineShapeScope`'s digest of the list, vertex descriptor and formats, palette, current matrix and the position and normal arrays' contents) together with the draw's vertex bytes, format, vertex descriptor, palette and current matrix; only while the arrays are those the shape's key digested (`OutlineShapeSource`), emptied with the shape cache and at 16 MB. Thick: 0.54 ms with interpolation off, 1.26 ms at 180 (Thin at 180: 1.58 ms); unthrottled at THICKEST 18.7 s -> 13.7 s. What is left at 180 is mostly hashing the vertex bytes for the lookup; the interpolated outline normal matrices PR #47 added to frame_interpolation.cpp (`record_outline_normal_interpolation`, keeping the shell's normals on the interpolated pose) stay under 0.1% of the GX thread. Frames 900 / 2300 / 3100 / 4500 at THICKEST byte-identical with compiled draws on and off. Recomp 2759877.

The outline pixel test failed on Windows because the fixture turns the GX thread off with `SDL_setenv_unsafe("AURORA_GX_THREAD", "0")`, which on Windows changes the Win32 environment while `gx_worker` reads the C runtime's (`std::getenv`): the GX thread still started and the fixture's draws went past its frame. It now uses `_putenv_s` there, and its new list mode 8 (the closed fixture's two sides as two draw commands of one list) checks that they merge into one draw with all 8 normals and the single draw's pixels; it fails with 76f2b16's merge turned off. Passes at 1x and 4x MSAA on the RTX 4070. Recomp 6d8f638; both in windows-build since c3ee1f9.

With interpolation on, a third of the GX thread's busy time with outlines on was then `outline_run_normals`: a digest of every draw command's vertex bytes for `append_outline_normals`' cache, and a copy of the normals into a new vector for each outlined draw. The shape's key already digests the whole list, so a run read from that list is now kept by the shape's key and the run's start and end in the list (with its format, palette, current matrix, vertex format and descriptor, and only while the arrays are the digested ones) and handed to the draw as a span (`OutlineNormalSpan`), uncopied; runs read from other bytes (a compiled list's strip) are gathered as before. Thick at 180: 1.41-1.42 ms -> 0.82-1.02 in three alternating rounds against c3ee1f9 (before PR #47: 0.84); Thickest 1.45-1.48 -> 1.02-1.33; interpolation off unchanged (compiled lists). THICKEST frames 900 / 2300 / 4500 byte-identical with compiled draws on and off, outline pixel tests pass. Recomp 6bc279d, windows-build af884ff.

What is left with outlines on, measured on the 9800X3D + RTX 4070: the GPU's share is within run-to-run noise (replay 004 unthrottled at 4.5x: 16-18 s for Off, Thin, Thick and Thickest alike; at 1x 11.2 s for all four); the frame worker's shell encoding (`PassEncoder::Flush` / `render_hull`: two uniform pushes, a pipeline and the vertex samplers per shell) is ~0.15 ms a frame with interpolation off and ~0.3 ms a game frame at 180; on the GX thread with interpolation off, `OutlineShapeScope` digesting each list's position and normal arrays at every call and the compiled path's per-draw digest of its vertex bytes, together ~0.15 ms (0.54-0.60 ms against 0.39 before PR #47).

## 83. A GPU that stopped answering froze the game for good on Direct3D 12 (bug report #849, 2026-12-19)

Bug report #849 (launcher 0.2.59, v0.7.29, Windows 10 19045, i7-10700K, RTX 3080 driver 621.40, Graphics API = Direct3D 12 chosen in the options, 3x, MSAA 4x, exclusive fullscreen 120 Hz): REX and Cobalt froze in games, then the whole PC hung. `gpu-driver-events.txt` has the NVIDIA driver resetting on 12-11 (two 153s), 12-18 (153, the MMU fault of §75 with the same ESR values, 153) and 12-19 (two 153s, five seconds apart), and each is matched by a hang dump of the recomp (`recomp-22476`, `recomp-25448` on v0.7.28, `recomp-5000` on v0.7.29). The last run's log ends with `Presentation job took 486.8 ms (... present 486.7)`, then the hang watch. Nothing came after it in the two minutes before the report was sent, and the launcher logged no exit: the game never came back.

**Cause:** in all three dumps the presenter is in SDL's `D3D12_WaitAndAcquireSwapchainTexture` > `D3D12_WaitForFences`, waiting for the fence of the frame in flight with `WaitForMultipleObjects(..., INFINITE)` while holding `submitLock`. In the two older dumps the frame worker waits for `submitLock` (in the newest its stack wasn't in the dump). The game thread waits for the frame worker (`wait_for_frame_worker_private_for` from `GX_HLE_FrameEndFlush`). The fence never completed and the wait never failed, so no removed-device error ever reached aurora and §20's new device never came. The PC-wide hang is the driver's reset. Why this PC's GPU stops at all is §75's open question (MMU-fault resets on NVIDIA with the recomp on Direct3D 12).

**Fix** (recomp `brawlonline/windows-build` 2db1abe, `AuroraSDL3Patches.cmake`): `D3D12_WaitForFences` and `D3D12_Wait` wait 100 ms at a time. After each wait, a removed device ends it with an error that names `DXGI_ERROR_DEVICE_REMOVED`, which aurora's lost-device path takes. A fence that is done although its event never came ends it as done. After 100 waits (10 s; Windows resets a GPU that answers nothing for 2 s), SDL removes the device itself (`ID3D12Device5::RemoveDevice`, this process only), which is the loss §20 recovers from. The waits are counted, not timed, so a PC that sleeps through a wait keeps its device. Both functions also returned still holding `submitLock` when a fence event could not be set (a removed device), and the next submit would have waited for good. They unlock now. Test hook: `WIICOMPILED_TEST_D3D12_HANG_AT_WAIT=N` makes the process's Nth fence wait see a GPU that finishes nothing.

**Checked:** the patches apply to a fresh SDL 3.4.4 tree, a second pass changes nothing, and SDL builds alone with llvm-mingw. The installed v0.7.29 with that `SDL3.dll` swapped in ran vanilla Brawl on Direct3D 12 (RTX 4070) with `WIICOMPILED_TEST_D3D12_HANG_AT_WAIT=1500`. The wait gave up after 10000 ms and removed the device, aurora logged the loss, a new Direct3D 12 device came in 519 ms, and the game went on. There was no other removal in the 75 s run. Not checked: a real driver reset, and Vulkan, whose waits SDL leaves as they are (its driver reports `VK_ERROR_DEVICE_LOST` instead). Takes the next EmissaryRecomp release.

**For the player:** until then, choosing Vulkan (or Automatic) in Options > Graphics is the setting to try. The MMU-fault resets have so far come almost only from NVIDIA PCs on Direct3D 12 (§75).

## 84. Starting the game slowed the whole PC (bug report #850, 2026-12-19)

Bug report #850 (launcher 0.2.59, v0.7.29, Windows 11 26200, Ryzen 7 5700X3D (16 threads), GTX 1080 Ti on Vulkan): the PC slowed down each time Emissary opened. The zip's three console.logs each start with `Enabled 14 priority pipeline compilation workers (22 background prewarm)` and then rebuild the cached pipelines: `Pipeline prewarm finished: 7562 pipelines in 7.0 s`, then 10,438 in 10.9 s.

**Cause:** the boot prewarm (pipeline_cache.bin's configurations, built again at each start; the driver's cache, §62, makes each build cheaper, not free) ran on the priority compile workers, every logical processor but two (14 of 16 there). The game's process is `ABOVE_NORMAL_PRIORITY_CLASS` (`RaiseWindowsProcessPriority`, for its timer and pacing), so those 14 threads ran above every other program on the PC for the whole prewarm. A pipeline a frame needed during it also waited for one of the 14 to finish.

**Fix (recomp 79aa4d5):** aurora `gfx/pipeline_cache.cpp`. Background builds (the boot prewarm, the prewarm at a new anti-aliasing setting, a pipeline first asked for outside a frame) get their own workers: half the logical processors (at most 11), at `SDL_THREAD_PRIORITY_LOW`. On Windows that is `THREAD_PRIORITY_LOWEST`, which in the game's class equals a normal program's priority (8) and is below the game's own threads (10). Background mode (4) was left out: a busy PC might then never run a worker that holds a driver or glslang lock a frame's pipeline is waiting for. The priority workers take only priority builds, so a pipeline a frame draws (moved out of the background queue as before) no longer waits behind the prewarm. Console line: `Enabled 14 priority pipeline compilation workers (8 background prewarm, low priority)`.

**Checked** on a Ryzen 7 9800X3D + RTX 4070 (Vulkan): the installed v0.7.29 and this build, each with its own copy of the same warm UserData (10,400 cached pipelines). CPU cycles while starting: v0.7.29 left 0 of 16 logical processors idle for its whole prewarm (5.5 s); this build left 4-6 idle, and its prewarm took 8.8 s. A normal-priority program's 1 ms timer while the game started, with 4 busy processes beside it, two runs each: v0.7.29 woke it up to 558 and 982 ms late (p99 17-19 ms, 61 and 75 wakes more than 5 ms late); this build at most 26 and 96 ms late (p99 3.4-3.8 ms, 36 and 39). Not checked: Direct3D 12, macOS, Linux, the reporter's PC. Takes the next EmissaryRecomp release.

## 85. Fighter outlines never drew on macOS, and each one stalled the game (bug report #860, 2026-12-19)

A Mac player (M1 Pro, v0.7.29, 3DS outlines on, frame interpolation 120) had "random shader stutters" though the game compiles its shaders at every start. Every outlined fighter's vertex shader failed to compile on Metal: §82's shell code calls GLSL's `inversesqrt`, which Metal calls `rsqrt`, and aurora writes one shader text for both, with the Metal prelude (`MslPrelude`, `gpu/shader.cpp`) aliasing the GLSL names Metal lacks (`round_even` and the `vec`/`mat` types). Nothing aliased `inversesqrt`, so Metal answered "use of undeclared identifier 'inversesqrt'" 174-183 times in each of the player's runs, once for every new outline shader. A failed pipeline is never written to the pipeline cache (§28, recomp 1cae0d0), so the start's prewarm never had them: each was compiled again at its first draw in every session and failed again (Metal compiles took 34 ms on average there, up to 341 ms). Each failure also logged its whole ~600-line source, 67 MB of console in one run. The shells themselves were never drawn on a Mac. Vulkan and Direct3D 12 compile the GLSL text, so Windows and Linux were not affected. The prelude now has `#define inversesqrt rsqrt`. Checked on the M4 Max with `newLibraryWithSource` (what SDL's Metal backend calls): the failing source rebuilt from the player's log fails as in the report, and with the alias it compiles, as do all 357 complete outline sources found in the five logs. The other 4 are log lines cut off by another thread's output. Not checked: a Mac game build with outlines on. Recomp b674596 on brawlonline/windows-build (after v0.7.30); takes the next EmissaryRecomp release.

## 86. AMD GPUs crashed on Direct3D 12: a draw's descriptors ran past the end of their heap (bug report #883, 2026-12-19)

Bug report #883 (SMOL#641, launcher 0.2.63, v0.7.31, Windows 11 26300, Ryzen 7 5800X3D, RX 9070 XT on driver 32.0.22042.14002, Graphics API = Direct3D 12): the game crashed as a Ranked game loaded, twice in a row (five exit code 1s that evening). The three minidumps all stop at the same instruction, `amdxc64.dll+0x188a0b1`: a 16-byte copy (`r8 = 0x10`) writing at the start of a page, on the frame worker recording a draw (`aurora::gx::render` > SDL's `D3D12_DrawIndexedPrimitives` > `D3D12_INTERNAL_BindGraphicsResources` > `D3D12_INTERNAL_WriteGPUDescriptors` > `ID3D12Device::CopyDescriptorsSimple` > the driver). One crash came on the character select while searching, before any stage loaded, so the costume and stage in the report played no part. Bug report #750 (BURN#595, another RX 9070 XT on Direct3D 12, older driver) had the same copy at a page start, and was put down to the PC then. None of the 17 other Windows RX 9070 XT players in our bug zips, all on Vulkan, had it.

**Cause:** an SDL command buffer writes each draw's descriptor tables one after the other into its two shader-visible heaps (65536 views, 2048 samplers) and takes new heaps once one is full. `WriteGPUDescriptors` checked only that the heap's next index was not past its end, not that the whole table fits, so a table started near the end was written past it. A sampler descriptor is 16 bytes on AMD, so the sampler heap is 32 KiB and ends on a page boundary; the descriptor meant for index 2048 went into the next page. If that page is unmapped, the driver crashes. If it is mapped, the write overwrites whatever is there, and the draw's table also runs past its heap on the GPU. It happens in every frame of a match: a P+ Ranked replay on Smashville, on Direct3D 12 with a counting line in SDL, filled the sampler heap each frame and started an 8-sampler table at index 2045 or 2046 (439 times in about 27 s), 5 or 6 descriptors past the end each time. On NVIDIA nothing crashed. Upstream SDL (main, 2026-12) has the same check.

**Fix** (recomp `brawlonline/windows-build` 8a6f899, `AuroraSDL3Patches.cmake`): a draw first counts the descriptors of every table it is about to write, in both heaps. If either lacks room, it takes new heaps before writing any and writes every descriptor table again: a table set before the switch points into heaps the command list no longer reads from, and SDL never set those again after its own switch. `WriteGPUDescriptors` also takes new heaps when the whole table does not fit, so no write can go past a heap's end (compute dispatches rely on that check alone).

**Checked:** the patches apply to a fresh SDL 3.4.4 tree, and `SDL_gpu_d3d12.c` compiles with the build's flags with no warnings. SDL built alone (with the counting line), swapped into a copy of the installed v0.7.31 replay player, played that replay on Direct3D 12 (RTX 4070): 473 heap switches, each taken before the table, no errors, and the match and the character select drew correctly. Not checked: an AMD GPU. Takes the next EmissaryRecomp release.

**For the player:** until then, Vulkan (or Automatic) in Options > Graphics avoids it.

## 87. Fighter outlines filled an off-screen fighter's bubble (bug report #924, 2026-12-20)

Bug report #924 (LZRD#891, launcher 0.2.64, Linux, Vulkan, 3DS Outlines on THIN): when a fighter went off screen, the outline in the small bubble that shows them was blown up. Reproduced in replay playback (P+ replay 014, Kirby off the right side of Yoshi's Island, game frame 5660): at Normal the bubble's Kirby was a dark blob, the shell over the whole fighter; with outlines off he was drawn normally.

**Cause:** Brawl draws the bubble's fighter with an orthographic projection (GX projection type 1) from 50 units, the model's view depth at +0x98 then. The 3DS shell (§70, §82) pushes each vertex out along its normal by width x edge size x distance / (120 x the projection's y scale) view units. Under perspective the divide by w, the vertex's depth (about the distance), takes the distance out again and leaves a fixed share of the picture's height, as on the 3DS. An orthographic projection divides by nothing, so the push kept the factor of 50: at Normal about 0.68 of the bubble's half height. The fighter model has a single g3d view, so the bubble is not a second camera view of the model. Recomputing the distance from the current view's matrices changed nothing; the projection was the cause.

**Fix** (recomp `brawlonline/windows-build` f05c878, `aurora-main/lib/gfx/outline.cpp` `build_geometry`): when the projection's w row is 0 0 0 1 (orthographic), the push leaves the distance out, for the same share of the picture as under perspective. The shell's depth bias there is the view-space distance perspective gives (edge_bias / 12 of the distance) through the projection's depth scale. Perspective draws are unchanged; the edge size still follows the model's distance.

**Checked** on the 9800X3D + RTX 4070: the replay's bubble shows a thin outline at Thin and Thick, and the same on Direct3D 12. The frame differs from the old build's only inside the bubble. `mkw_outline_render_tests` draws an orthographic quad covering the perspective one's pixels: its shell changes 0 / 50 pixels (1x / 4x MSAA) against the perspective quad's 148 / 160, and 352 with the old shader (the test fails there). At 8x MSAA the existing depth compensation check fails both before and after this change. Not checked: Linux, Metal, a live match. Takes the next EmissaryRecomp release.

## 88. A texture address with no memory behind it froze the game (bug report #954, 2026-12-22)

Bug report #954 (BLUE#727, launcher 0.2.64, v0.7.33, Windows 11, i5-9400F): Knuckles' grounded side special on Project+'s Subspace stage ruined the game and, it seemed, the ping. In that room game the match fell to about 10 frames a second three times: 4, 29 and 23 frames that took 1 to 3 s each, all of it processor time in the game's code. The network was fine; the game was too busy to answer.

**Cause:** an effect was drawn with a texture record whose data pointer was 0x09000600, where the Wii has no memory. `GuestToHostPtr` (`gx_utils.cpp`) asked `Memory::GetPointer` for it. A miss there writes a report of the guest's state (`ResolveRegion`, `memory.cpp`: over a hundred flushed lines with hexdumps and a symbolized host stack) and then throws; the caller caught the exception and went on. So each such particle of each frame wrote a whole report. console.log had 592 of them in its last 8 MB.

**Fix** (recomp `brawlonline/windows-build` 908f158): `GuestToHostPtr` asks `Memory::Contains` first and logs one line per address. `ResolveRegion` writes its report once per guest call site, for at most 32 sites, and only throws after that, which covers the other callers that catch the exception. What is drawn is unchanged: `GXLoadTexObj` refused such a texture before too.

**Checked** on the 9800X3D + RTX 4070: the move alone did not bring the address up here, so the test writes it into 122 live effect textures. v0.7.30 (the same code) then ran the move at 12 frames a second, the fixed build at 60, with one line logged. `jit_mem_tests` passes. Not checked: an online match, Linux, macOS, and why the game's effect had that address: its record was in the second player's fighter memory, so probably the game's own data. Takes the next EmissaryRecomp release.

## 89. No rumble on a GameCube adapter that doesn't report its second plug (bug report #977, 2026-12-22)

Bug report #977 (FRSK#659, launcher 0.2.64, v0.7.33, Windows 11 26200): rumble worked in Dolphin, never in Emissary. Vibration was on (`[controller] rumble = true`), and both read the same Brawl save, so the game's own Rumble option was the same. The controller is on a GameCube adapter (057E:0337), and Dolphin's log gives its port status as 0x10: wired, without 0x04, the bit for the adapter's second (power) USB plug.

**Cause:** SDL's adapter driver (`SDL_hidapi_gamecube.c`) allows rumble only while the status byte has 0x04. Without it the controller is opened as one that cannot rumble, and each rumble command is refused with an error nothing logs. Dolphin (`GCAdapter.cpp` `Output`) sends the command to every wired controller. This player's adapter runs the motor without ever reporting the bit.

**Fix** (recomp `brawlonline/windows-build` eb897aa, `AuroraSDL3Patches.cmake`): every wired controller may rumble; a WaveBird still does not. Without 0x04, a stop is the plain 0 Dolphin sends instead of SDL's brake (2), which is not known to work on such adapters. With 0x04 nothing changes.

**Checked:** the patches apply to a fresh SDL 3.4.4 tree and to an already patched one, and change nothing the second time. The real driver file, compiled into a small test that feeds it adapter packets and captures what it writes: at status 0x10 the stock driver writes nothing; the patched one writes 1 to start and 0 to stop. 0x14 gives 1 and 2 as before, and a WaveBird nothing. Not checked: a real adapter, the whole recomp built with it, a Linux build on the system's SDL (not patched). Takes the next EmissaryRecomp release.

## 90. A search that never ends: Emissary started outside the launcher (bug report #979, 2026-12-22)

Bug report #979 (FRSK#659, launcher 0.2.64, v0.7.33, Windows 11): a long time in the queue with no match while other people got theirs. The matchmaking server had no search from them before the report. The game they waited in was started without the launcher (from its own file or a taskbar pin): its console.log has no `[brawl-online]` line, the launcher's log has no start for it, and the first of two such runs was still v0.7.24's engine after v0.7.33 was installed.

**Cause:** the launcher turns the online core on through `BRAWL_ONLINE_CORE`. Without it the plugin leaves Brawl's own Wi-Fi menus alone, and With Anyone there goes to Nintendo's practice room (`sqNetAnyOkiraku`, `STGOnlineTraining.PAC`, `info_wifi_practice`), which waits for servers that are gone. It looks like our search. Pressing Play in the launcher while that game was open then failed with "Could not link the SD card into EmissaryRecomp's folder (EEXIST...). It must be on the same drive as the game files."

**Fix:**
- Recomp (`brawlonline/windows-build` 68cfd27, `engine_loader.cpp`): the copy in `emissary-recomp/program`, started on Windows without `BRAWL_ONLINE_CORE`, first says "Start Emissary from the Brawl Online launcher to play online." OK goes on to the game, offline as before. Not for the launcher's own starts, the hidden snapshot maker, `--engine` and the like, or a download unzipped elsewhere.
- Launcher (`launch.rs` `link_or_replace`): a card in the recomp's folder that another program holds (EBUSY) is "Emissary is already open. Close it first.", the text Play already had for a game the launcher knows of.

**Checked:** the loader built alone with a stub engine, started all five ways: only the start by hand shows the box, and the engine runs after it. The launcher's card test holds the old card as the game does. Not checked: a whole recomp build, or the launcher against a real game started by hand. macOS and Linux show no notice. Takes the next EmissaryRecomp and launcher releases.

## 91. The end of a Landmaster slowed the whole game (bug report #980, 2026-12-22)

Bug report #980 (BLUE#580, launcher 0.2.64, Windows 10, Dolphin, vBrawl rooms with items): severe frame drops from the end of Fox's, Falco's or Wolf's Final Smash until the Landmaster is gone. The reporter's own PC kept up: about 3.5 ms of game code a frame. Their Dolphin was following the peer's speed, down to 38 to 57 fps for a few seconds. Each such spell had the same other player in the game, whose recent games were on EmissaryRecomp v0.7.33 with slow re-run frames; Landmasters in games without them had none. Dolphin itself shows no extra cost at the ending, also at 6x resolution with 4x MSAA.

**Cause:** while it disappears, the Landmaster is a wireframe (`polygon7` of `FitFoxFinal.pac`, the same in Wolf's): 3,256 line strips of 3 to 15 vertices. Aurora merged neighbouring triangle draws but never lines, so each strip was a draw command of its own: 3,354 a frame against about 235 otherwise. With frame interpolation each is encoded again for every shown frame. A PC near its limit falls behind there, and online everyone waits for the slowest one.

**Fix** (recomp `brawlonline/windows-build` d7d18fd, `aurora-main/lib/gx/command_processor.cpp` `handle_draw`): a line strip is drawn as the line list it equals (v0 v1, v1 v2, ...). A line list joins the one before it as more instances when no state changed in between.

**Checked** on the 9800X3D + RTX 4070, Direct3D 11, Fox on Final Destination, the same replayed input in the old and the new build. 16 captured frames of the wireframe are pixel-identical, with 3DS outlines off and on. In the two seconds around the ending, draw commands fell from about 1,600 to 300 a frame. The ending's extra cost, unthrottled, fell from 0.6-1.5 ms to 0.2-0.4 ms a frame (three noisy runs each). At 120 fps interpolation, encoding fell from 6.3 to 2.1 ms a game frame over the same two seconds, and the pictures look the same by eye; they can't be compared pixel by pixel, because the shown moments differ from run to run. Not checked: a slow PC, an online match, the other player's own logs, Falco and Wolf in game, Direct3D 12, Vulkan, Metal. Takes the next EmissaryRecomp release.

## 92. Shaders compiling in a match held up the game (bug report #985, 2026-12-23)

Bug report #985 (PURP#386, launcher 0.2.64, v0.7.33, Windows 11 26200, i7-11700K (16 threads), RTX 5060, Graphics API = Direct3D 12, Predict 180, 3DS outlines): the game lags and loses inputs while it compiles shaders in a match. The log of his offline Project+ games has it at the first match on a stage: `Slow render frame: 27.7 ms (seal 27.5 [... staging 27.5 (unmap 0.0 copy 0.1 map 0.0) ...]; 37 pipelines queued)`, with 100 to 300 new shaders a match at 117-163 ms each (Windows' HLSL compiler, up to 477 ms).

**Cause:** a pipeline seen for the first time is built while the game runs. The draw is skipped until it is ready, so nothing waits for the pipeline itself, but the priority workers building it are every logical processor but two (14 of his 16), at the same priority as the game's threads. The frame worker's seal waits for each of its frame interpolation helpers, and those waited for a processor behind the compilers: the time is in none of the seal's own steps.

**Fix (recomp d69ad23):** aurora `gfx/pipeline_cache.cpp`. On Windows the priority workers run at `THREAD_PRIORITY_BELOW_NORMAL`: one step under the game's threads, still above the boot prewarm's workers (§84). `AURORA_PIPELINE_PRIORITY=normal` and `AURORA_PIPELINE_WORKERS=<count>` are there to compare.

**Checked** on a Ryzen 7 9800X3D + RTX 4070 with a Project+ replay on Direct3D 12, an empty shader cache and the reporter's Predict 180 and 3DS outlines. Old and new at the same moment, each on half the CPU (6 workers), halves swapped each time, six pairs: slow render frames in the match 40 -> 1, game pictures more than 20 ms apart 64 -> 54, time lost to them 473 -> 379 ms. On all 16 threads, one run at a time: 54 slow render frames in 8 old runs, 6 in 6 new ones; the pictures there had bursts of 13-46 ms inside the present call in old and new runs alike, with other games using the GPU, and show no gain. No desyncs. Not checked: the reporter's PC, inputs, an online match, Vulkan. Linux and macOS are unchanged.

**What is left:** each shader still compiles the first time a PC sees it, and is kept after that. On Direct3D 12 that is tens to hundreds of ms each; Vulkan takes 7-37 ms (§62), so Vulkan is the setting to try. Compiling with FXC's optimizer off took 15.5 ms a shader instead of 28.4 (40 of them, one at a time) but gave the driver 2.2 times the bytecode: not taken. Ending first-time compiles in matches would take a list of known pipelines shipped with the game and built in the background at the first start.

## 93. Every start compiled our half of every shader again (board card 2457, 2026-12-24)

A player on Discord asked why Emissary recompiles shaders on every launch. The title card's "Compiling shaders... N to go" is the boot prewarm: every pipeline the PC has ever drawn (`pipeline_cache.bin`, 2,000 to 10,000 on players' PCs) is built again. The drivers' work comes from a file (§62 for Vulkan, §19 for Direct3D 12). Since §84 the prewarm also has half the workers, at low priority: in the bug reports' logs, a typical 16-thread PC went from about 3 s to 6 s.

**Cause:** both files start from the SPIR-V. Making it from the generated GLSL (glslang) was kept nowhere, so each start compiled about 9,000 shaders that had not changed.

**Fix (recomp `brawlonline/windows-build` e4d574b, aurora `gpu/spirv_cache.cpp`):** each shader's SPIR-V is kept in `UserData/Cache/shader_cache_spirv.bin`. The key is the GLSL, its stage and glslang's version, so a changed shader generator only compiles the shaders it changed. Records go through zlib (178 MB of SPIR-V for a 9,900-pipeline P+ cache, 58.5 MiB in the file) and are checked when read; a damaged one is compiled again. The file is read at once at a start and its copy in memory freed when the prewarm ends. If most of it (and at least 8 MiB) went unused, it is written again without the unused shaders. The launcher already copies every file of `Cache` to the playback program. `AURORA_SPIRV_CACHE=off` turns it off. Metal takes the MSL source itself and is unchanged.

**Checked** on a Ryzen 7 9800X3D + RTX 4070 with a real P+ cache (about 9,900 pipelines, 16,910 shaders), from the program's start to the end of the prewarm:

| | Before | First start with the fix (no file yet) | Next starts |
|---|---|---|---|
| Vulkan | 8.4-10.6 s | 6.0 s | 2.1 s |
| Direct3D 12 | 7.7-7.9 s | 5.6 s | 2.0 s |
| Vulkan, held to 4 logical processors | 17.0 s | 11.0 s | 2.2 s |

The driver's own files were warm in all of them. After a driver update the driver's half is compiled again once, as before. `mkw_spirv_cache_tests` covers a cut-off file, a damaged record, a file of something else and the trimming. Not run on Linux, Android or an AMD GPU.

**Not taken:** more workers while the title card is up. 14 instead of 8 at the same low priority saved about a second on the one start without the file, and a normal program's 1 ms timer woke more than 5 ms late 125 times instead of 3 (§84's complaint).

**Skins** hardly add to the list: 18 downloaded costumes had 8 material and shader setups that none of 1,300 stock costumes has.

## 94. A DIY controller's "Button 2" could not be bound (bug report #1073, 2026-12-26)

**Report:** ODIE#867 (launcher 0.2.76, Linux, a rectangle controller on an Arduino Leonardo): one button does nothing in Options > Controls. Dolphin lists it as "Button 2" with SDL and "C" with evdev, and the player's GCPadNew.ini has it on X.

**Cause:** the Button rows and aurora's PAD code only knew SDL's named gamepad buttons. For a controller it has no entry for, SDL on Linux makes the names from the evdev codes and gives `BTN_C` and `BTN_Z` none. Such a button never reached the prompt, which cleared the row after its 10 seconds. Dolphin offers these buttons by their joystick number.

**Fix (recomp `brawlonline/windows-build` e4939f8):**

- A joystick button the mapping leaves out can be bound. It shows as "BUTTON N" with Dolphin's number, and Config.toml's `[controller]` holds `button_N` (0 to 63). The game, L and R's travel, and the options menu's own A and B all read it.
- It is bound when it is let go, and only if no trigger moved. A PlayStation pad on Linux without SDL's own driver reports L2 as such a button as well as an axis, and L2 has to stay analog.
- The `[controller]` lines are shared by every pad. On a pad where joystick button N has a name, a `button_N` line is skipped and that pad keeps its own binding.

**Checked** on Windows with an SDL virtual joystick that has the Leonardo's button order and the names SDL's Linux code gives it, against the options menu's own prompt code: binding, reading, the saved line, a new start, and the PlayStation L2 case. The whole program builds with it. Not run on Linux or with the player's controller.

## 95. A match's music waited for a busy drive (bug report #1116, 2026-12-27)

**Report:** TST#67 (launcher 0.2.77, v0.7.40, Windows 11, Ryzen 9 7900X, RTX 5070): stutters playing offline. The game folder is on a second drive (F:), the disc on C:. Their log has matches that stop for 50 to 450 ms at a time, `slow frame 447.2 ms: game 446.42 (gx 0.00, disc 0.00 in 0 reads)`.

**Cause (from the log, not reproduced here):** Project+'s songs are read from the SD card a piece at a time, on the thread the whole game runs on, so a drive that is slow to answer stops the game. The slow-frame line did not count card reads. Two things point to them: the matches whose song came from the disc, which is read into memory whole, had 0 and 1 stops, and those with a song from the card up to 16. The game also added to that drive's work itself. The Vulkan pipeline cache (§62, 200 MB for this player) was written whole for every few new pipelines, 1 to 5 times a match; in the match with 16 stops, two of those writes took 9 s instead of 1.6.

**Fix (recomp `brawlonline/windows-build` 2f4ecfc):**

- A song on the card is read ahead on a worker thread, up to 8 MB (`sd_read_ahead.h`), the launcher's custom songs too. The bytes are dropped: the system keeps them in memory, and the game's own read finds them there. Only reads at a pace count, so loading is unchanged. `[sd] read ahead:` in the log.
- The Vulkan pipeline cache is written once 64 new pipelines are built. Fewer than that are built again at the next start, and saved then.
- The slow-frame line has `card N in N reads`.

**Checked:** `mkw_sd_read_ahead_tests`, and an offline Project+ match on Bowser's Castle, whose song was read ahead whole. Not checked: a slow drive, the reporter's PC. A song's first second and the files of a loading screen are still read on the game's thread.

## 96. A GameCube controller did nothing with an XInput pad connected (bug report #1130, 2026-12-28)

**Report:** LUNA#152 (launcher 0.2.77, v0.7.40, Windows 11): Emissary doesn't pick up the controller's inputs, "insufficient permissions or something". Their controller is in socket 1 of a GameCube adapter, and an XInput pad is there too. Dolphin.ini has the adapter on ports 1 and 3 and a standard controller (`XInput/0/Gamepad`) on port 2.

**Cause:** all three logs have `[pad] controllers: P1=XInput Controller #1 P2=Nintendo GameCube Controller`. SDL's adapter driver gives a controller its socket's port, but SDL's XInput driver then asks for the port of its own pad number (XInput pad 0: port 1), and SDL moves whoever has it to a free one. So the GameCube controller became port 2, where the recomp reads Dolphin's standard controller instead, and port 1 was the XInput pad.

The permissions message is most likely Dolphin's Controllers window, which they opened over the game in two of the three runs: it says so about the adapter while the game has it open. It is not the cause.

**Fix (recomp `brawlonline/windows-build` 1b0caa3, `AuroraSDL3Patches.cmake`):** a controller that is not the adapter's takes a free port instead of an adapter controller's. A port picked in the options still counts.

**Checked:** SDL built with and without the patch, with virtual controllers asking for the ports the two drivers ask for. Without it the adapter's controller lands on port 2, as in the report; with it, on its socket's port. Without an adapter nothing changes. Not checked: a real adapter, and a full build of the game.

## 97. The B0XX layout and a keyboard set up in Dolphin (bug report #1136, 2026-12-28)

**Report:** ANGE#858 (launcher 0.2.77, v0.7.40, Windows 10): the B0XX keyboard setting doesn't work properly and conflicts with a keyboard already set up in Dolphin. Dolphin.ini has a standard controller on `DInput/0/Keyboard Mouse` on ports 1 and 3 and the adapter on port 4; Config.toml has `[gc_keyboard] layout = "b0xx"`.

**Cause:** on a port Dolphin's settings play, Options > Controls left out the recomp's own keys, the B0XX layout with them (§15). A keyboard player's own port is such a port, so B0XX could only be turned on for another one. The reporter's last log gains `P4=keyboard/script` during the run. Dolphin's keys still played port 1, so one key press moved both players.

**Fix (recomp `brawlonline/windows-build` 06cdc17):**

- A port whose device in Dolphin is the keyboard has the "Keyboard layout" row too: STOCK is its keys in Dolphin, B0XX plays the port with the B0XX keys, whose rows follow. It is saved per port (`[gc_keyboard] b0xx_port_1` to `_4`), apart from `layout`, so nobody's controls change by themselves. It counts only while Dolphin has the keyboard on that port. No new words in the menu.
- While the B0XX keys play any port, Dolphin's keyboard and mouse bindings rest on the others (`ciface::Core::SetKeyboardMouseBlocked`, the chat box's switch). Controllers play on. The log says `Dolphin's controls: keyboard and mouse rest, the B0XX keys play`.
- STOCK keys on an adapter port still play beside Dolphin's: two players can share a keyboard that way.

**Checked** on Windows with the reporter's ports, through the program's own pad read (`PAD_HLE_SampleLocalPads`) and menu rows, with a real key press: before, one key gave B on port 1 and A on port 4; now only the B0XX port. Also the look between reads, the chat box, the setting read back, and the port moved to a controller in Dolphin. The whole program links, and the rows were looked at in Brawl's menu. Not checked: a match, macOS and Linux.

## 98. Binding L or R changed the options menu's tab (a post on X, 2026-12-29)

**Report:** a player on X: while remapping their controls, "every time i'd press a button like L or R it would change tabs". They also say it "completely remapped how my controller works"; no build, controller or log.

**Cause:** Options > Controls binds a button as it goes down. While a row waited for one, the menu did not read the controllers, so on the next frame the button bound looked newly pressed. L and R changed the tab, START closed the menu, B went back to the tabs and the D-pad moved to another row. The binding itself was saved.

**Fix (recomp `brawlonline/windows-build` 119118f):** the menu reads the controllers while a row waits, and hears nothing until the button is let go (a second at most, for a trigger that never rests). Home (guide), or Back and START, do not close the menu while a row waits.

**Checked** with the real menu and prompt code and virtual controllers, an Xbox pad and a GameCube controller: 12 of 17 bindings moved or closed the menu before, none now, and L and R still change the tab otherwise. The whole program links. Not checked: a real controller, keyboard bindings, macOS and Linux. The "completely remapped" part is not explained.

## 99. Freezes in a match that the log left out (bug report #1179, 2026-12-30)

**Report:** BEDB#847 (launcher 0.2.78, v0.7.41, Windows 11, i5-12450H with an RTX 3050 Laptop, Vulkan): lag in matches. Their first day on EmissaryRecomp.

**What the logs show:** eight Unranked matches, all at 59.3-59.9 fps. The two played to the end have no late frame. They quit the other six within 5-29 s: one was a bad line (112 ms ping, jitter 19-22 ms on both sides, 5 and 7 waits), one was clean, and the other four each have one freeze of about 90-137 ms. What the game did in them (card, disc, drawing) is not known: none of the four is in console.log.

**Not found:** what the freezes are. The first suspect is shaders seen for the first time (400 built in that run at 10-17 ms on average, the longest 168 ms), but only one freeze sits next to such a line. Of 826 matches in other recent reports' logs, 84 have a freeze over 90 ms.

**Why the log could not say:** console.log takes 30 `slow frame` lines a minute. Frames of 20-25 ms, most of them in the menus, used all 30 in each of 16 minutes (480 lines, 420 of them under 25 ms), so four freezes have no line.

**Change (recomp `brawlonline/windows-build` 1df0d8a, `vi.cpp`):** frames over 50 ms have 30 lines a minute of their own, and each line ends with `pipelines N built, N queued`. The freezes themselves are not changed.

**Checked:** compiles with the build's flags. Not linked or run.

## 100. Stutter at 60 fps in Exclusive on a fast laptop screen (bug report #1189, 2026-12-30)

**Report:** ZZZZ#481 (launcher 0.2.78, v0.7.41, Windows 11, RTX 5060 Laptop, 2560x1600 at 165 Hz): hitching, lag and stuttering with the frame rate at 60; higher frame rates were fine.

**Cause:** Exclusive takes the fastest mode that is a whole multiple of the frame rate. This screen has no 120 Hz mode, so 60 frames switched it from 165 to 60 Hz, while 180 kept 165 (console.log has both, switched back and forth just before the report). At 60 Hz the frames come exactly as fast as the screen refreshes: one that is a hair late misses its refresh, and the picture before it stays for two. A G-Sync / FreeSync screen cannot follow the frames there either (as #419). The game was not slow: their full online match ran at 59.9 fps with 4 late frames of 13,437.

**Fix (recomp `brawlonline/windows-build` 08bea60, `exclusive_mode.hpp`):** a desktop at least twice as fast as the frames is left only for a mode at twice the frames or more. 165 Hz without a 120 Hz mode now stays at 165 for 60 frames, as in borderless. Unchanged: 144 Hz with a 120 Hz mode takes 120 for 60 and for 120, 240 Hz stays, and 75 Hz takes 60.

On a fixed-rate 165 Hz screen, 60 frames are shown for 2 or 3 refreshes each (12 or 18 ms), a little uneven but without whole-frame hitches.

**Checked:** `exclusive_mode_test.cpp` has the case (it fails with the old rule), and `window.cpp` compiles with the build's flags. Not checked: the whole program, and a real 165 Hz screen; the stutter was not reproduced here.

## 101. A drive that stopped answering cost a Ranked set (bug report #1193, 2026-12-31)

**Report:** REIN#636 (launcher 0.2.78, v0.7.41, Windows 10, i5-7500, GTX 1660 SUPER; #768 in §74 was the same PC): "laggy player disconnected but somehow i lost? i was up 1-0".

**What the logs show:** it was the reporter's own game that stopped. Game 2 passed the start barrier at 43:45.6, then its window did not respond for about 18 s. The opponent's game gave up after 10 s ("the countdown's input never came"), and the server heard nothing from the reporter's game for 8 s, so the set counted as theirs to lose. The stack logged during the stop is `IsoDisc::Read` under `DVDReadPrio_HLE`; the file is `item/littlemac/ItmLittlemacParam.pac`, 13 KB. The disc image is on C:. The same drive took 16.1 s for one line of dolphin.log in the session before, with nothing waiting for it that time.

**Cause:** the drive stops answering for about 16 s at a time, which is not ours. But the game should not have needed it then. Brawl picks an Assist Trophy and Pokemon for each match and reads their files from the disc in the match's first frames, on the thread the game runs on. In 23 matches in the report's logs, `item/` and `info/portrite/` are all the game read from the disc once a match ran, beside songs already in memory (§68). The read cache (§43) never had them: it fills its 1 GiB in disc order, 397 MiB of it with `dummy1.dat`, `dummy2.dat` and `border.dat`, the disc's padding, and ends inside `fighter/`.

**Fix (recomp `brawlonline/windows-build` 91d5d72, `dvd.cpp` `PreloadRank`):** the cache takes `item/` and `info/portrite/` first (977 files, 20 MB) and leaves the padding out, so all of `fighter/` and the menus fit too. A PC with little free memory, whose cache is small, has the items as well. Windows only, as the cache is.

**Checked:** built with rbuild.cmd and booted with a Rev 1 ISO: `read cache: 2901 file(s), 1023 MiB`, the number worked out from the disc's file list for the new order (1216 before, as in the report's logs). Not checked: a match, a drive that stalls, the reporter's PC. A song or a mod's file on the SD card still waits for the drive, and so does the thread that talks to the server (its silences count against a player in Ranked).

## 102. The GameCube adapter set in game stopped working in the match (bug report #1206, 2026-12-31)

**Report:** TEQ#951 (launcher 0.2.78, Windows 11): "had gamecube controller, turned on in settings, went to match, once in match controller stopped working. next game i go to type to my opponent and my controller dc's again".

**What the logs show:** the game started with port 1 a standard controller on an Xbox 360 pad (`SIDevice 6`). The player set the GameCube adapter in Dolphin's Controllers window over the game, and `[pad] controllers: P1=Nintendo GameCube Controller` followed. Then `Dolphin's controls: loaded again (on)` came twice with no Controllers window open (as a match started, and later in a match), each time with `[pad] controllers: none` next. The report's Dolphin.ini has `SIDevice0 = 6` again. The adapter and the controller were fine.

**Cause:** the core in the recomp reads Dolphin.ini once at start, and its save (core/compat `IniLayerLoader`) wrote every setting back as read then. Dolphin's window is another program, so its change was only in the file, and the core's next save undid it: the chat box moved, opened or closed, its text size, Options > Screen. The recomp saw the file change and took port 1 away from the adapter.

**Fix:** a save writes only the settings the game itself changed since it last read or wrote the files. If a file is gone, empty or unreadable, everything is written as before. Dolphin itself is unaffected: there the Controllers window is part of the game's own program.

**Checked:** `brawl_online_core_smoke --configtest <scratch folder>` (core/standalone) goes through the report: port 1 set to the adapter by another program, then a save of the chat box's place. It fails on the code before (`SIDevice0 = 6`) and passes now. Not checked: the whole recomp in a match, a real adapter.

## 103. Shaders built again at every start (bug reports #1257 and #1248, 2027-01-01)

**#1257:** LZRD#891 (launcher 0.2.83, v0.7.42, Linux, RTX 2070, 3DS Outlines on): over 30,000 shaders to compile at each launch, since the outlines and Shading came.

- **The list was queued for the wrong depth format first.** 3DS Outlines draw with a depth + stencil target, other pictures with depth only. The saved outlines were only applied at the first frame, after the boot prewarm had queued every pipeline for depth only (10,500 here). The change then queued the list again (about 22,000) behind them. What was queued for the old format or anti-aliasing was never dropped: changing MSAA in the menu took the queue to 69,000.
- **Every look ever tried was built**, on or off: each Shading mode, and the outlines' shells.
- **Closing early lost everything.** The driver's data was saved only once the queue was empty, and a close ends the process without a shutdown. The player's 14:57 start built 21,000 pipelines, was closed after a minute and saved none.

**#1248:** JAM#302 (launcher 0.2.83, Ubuntu, a laptop with an Intel GPU and an RTX A5000). One `vulkan_pipeline_cache.bin` served both GPUs, so a start on the other one began empty and then wrote over the first one's. Intel's driver needs over 70 KB a pipeline, 542 MiB for 7,400: written, then refused at the next start for being over 512 MiB. (The NVIDIA driver was updated between those starts too; one slow start after that is normal.)

**Fix (aurora `gfx/pipeline_cache.cpp`, `gpu/gpu.cpp`, `AuroraSDL3Patches.cmake`):**

- The saved outlines and Shading are set before the device is made, so the prewarm builds for the right target once.
- A change of target or Shading drops what is queued and not asked for yet, then queues the list again.
- Only the looks that are on are built. The others stay in the file, and turning one on queues its pipelines. Their SPIR-V is not trimmed (§93).
- The driver's data is also saved when the window closes, and every 60 s during a long queue. A close waits for a save under way.
- The file is `vulkan_pipeline_cache_<vendor>_<device>.bin`, one for each GPU, up to 1.5 GiB (512 MiB on Android). The old file is renamed if it is this GPU's, else left alone.

**Checked** on a Ryzen 7 9800X3D + RTX 4070, Vulkan, 3DS Outlines on, a list of 3,000 real pipelines plus 3,000 outline bodies and 3,000 of another look, NVIDIA's own disk cache empty at each start:

| | Before | Now |
|---|---|---|
| Pipelines built at a start | 11,200 | 4,600 |
| First start closed after 14 s: saved | nothing | 14.9 MiB |
| The start after that | 26.4 s | 17.5 s |
| A start with everything saved | 3.0 s | 2.4-2.5 s |

Also: the old file renamed and read, another GPU's old file left alone, a look that is on (Polygonal) built at the start, `mkw_spirv_cache_tests`. Not checked: Linux, an Intel or AMD GPU, changing Shading while the game runs. Not explained: #1257's 14:57 start took 26-40 ms a pipeline although it had read a 194 MiB file, against 7 ms the evening before with the same driver.

## 104. A GPU that stopped answering froze the game for good on Vulkan (bug report #1245, 2027-01-01)

**Report:** SCRB#807 (launcher 0.2.83, no description; the three freezes are on v0.7.41, Windows 11 26300, Ryzen 7 5800X, RX 9070 XT, AMD driver 26.12.1, Vulkan, exclusive fullscreen 120 Hz). The game froze on 12-30 at 15:42 (1263 frames into a match) and 17:36 (Ranked, in the bans after game 1), and on 12-31 at 15:11 (frame 890 of a match). Two of the three logs end on a 200 ms present. The third game stood frozen for 2.5 hours, and beside it the launcher's own GPU process hung for 85 to 100 s and died, six times. Windows logged no driver reset.

**Cause:** the same in all three hang dumps. The presenter (`VULKAN_WaitAndAcquireSwapchainTexture`) and the frame worker (`retire_finished_work_without_present`) both wait in SDL's `VULKAN_WaitForFences`, inside `amdvlk64.dll`, and the game thread waits for the frame worker. `vkWaitForFences` had no time limit. §83 gave Direct3D 12 one and left Vulkan alone, expecting its driver to report `VK_ERROR_DEVICE_LOST`; this one reports nothing. Why the GPU or its driver stops finishing work on that PC is not known. The launcher's GPU process hanging too points at the PC's graphics as a whole. The ten other recent log zips from RX 9070 XT PCs on the same driver (several are one player's) have no such freeze, and nothing v0.7.41 changed in the drawing explains it.

**Fix** (recomp, `AuroraSDL3Patches.cmake`, `gpu/gpu.cpp`, `aurora.cpp`, `gx_copy.cpp`, `gx_frame.cpp`):

- The wait goes 100 ms at a time. After 100 of them (10 s, counted in waits, as in §83) SDL marks the GPU as stopped, and every later wait and submit fails at once.
- The game then closes in order, with exit code 0x4c, for which the launcher has a message. It makes no new device: Vulkan can't take a stuck one away as Direct3D 12 can, and destroying it may wait for the same work.
- Outside a match the game runs on until its save is written. It crashed there after any lost device that closes the game: the menu overlay drew with no ImGui frame begun. The overlay is left out now, and the game no longer waits 100 ms for a picture several times a frame.

Test hook: `WIICOMPILED_TEST_VULKAN_HANG_AT_WAIT=N` makes every fence wait from the Nth on see a GPU that finishes nothing.

**Checked** with the hook on an RTX 4070, vanilla Brawl, hanging at the first screen and at the title: the game gives up after 10 s, closes within 0.2 s of that with code 0x4c, and at the title writes both save files first. Without the hook it runs on. The patches apply to a fresh SDL 3.4.4, and a second pass changes nothing. Not checked: a real hang, an AMD GPU, a match. Recomp a3e5e50 on brawlonline/windows-build (after v0.7.43); takes the next EmissaryRecomp release.

## 105. Pokémon Stadium 2's big screen flickered online (bug report #1256, 2027-01-01)

**Report:** VS#546 (launcher 0.2.83, v0.7.42, Windows 11, GTX 970): the big screen on PS2 flickers, maybe because of an old graphics card. It is not the card. In their log's PS2 match 43% of the frames came after a rollback, and frame interpolation is off.

**Cause:** while the big screen shows the fight, it draws the EFB copy the pass before it made. Since a8231d1 (2026-11-28) a rollback's last re-run is not drawn when nothing shows it, so it makes no copy either. The copy left is then the last presented frame's, drawn from the inputs the rollback has just corrected. After every such correction the screen shows the wrong pose or place for one frame. Dolphin draws the last re-run and has no such bug. Nor does the game with Interpolate or Predict on, where nothing extra is hidden.

**Fix** (recomp, `lib/gx/gx.cpp`, `runtime/src/brawl_online_core.cpp`): aurora counts the draws that use a copy made 1 to 16 frames earlier (`aurora_carried_copy_samples`). While that count moves, and for 120 passes after, the last re-run is drawn again. It names no stage, so a mod's stage with such a screen is covered too. Brawl's name tags, drawn once and kept, don't count.

**Checked** on an RTX 4070, Vulkan, with the sync test at distance 3, seeded, the same scripted inputs and deliberate mispredictions in each run. 400 frames of the game's own pictures in a row, against a run with `PPR_GPRB_RESIM_HIDE=0` (every re-run drawn):

| | Frames where the big screen differs | At most | Rest of the picture |
|---|---|---|---|
| v0.7.42 | 86 | 3,782 px | the same |
| With the fix | 2 | 251 px | the same |

The two left are the big screen seen inside itself, which needs the re-run before the last one; the core hides that one in Dolphin too.

Cost of a re-run frame, two runs each: on PS2 0.91 and 0.92 ms before, 1.09 and 1.14 ms now; on Battlefield 0.94 and 0.87 ms before, 0.82 and 0.85 ms now, so other stages keep what a8231d1 saved. (The fixed build also has v0.7.43's changes.)
Not checked: a real match between two players with the fix, a GTX 970, other mods' PS2. Recomp a9ca54c on brawlonline/windows-build; takes the next EmissaryRecomp release.
