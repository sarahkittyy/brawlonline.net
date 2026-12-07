# Play Anything: built-in games and a queue for every game (design proposal)

_2026-12-02. Branch `play-anything`. Section 0 says what is built and tested (round 6); the sections after it are the five rounds of mockups that led there. Section 0 (round 5) has what Sarah decided and what is still open; section 0.2 how the page gives way in a narrow window; section 0.1 what her Raturdays link and a search for other mods found; section 6.2 how a game is published and updated. Her card, 2026-12-02: "your job tonight is to set up the ui for queueing for any game, not just P+. the goal is to have another button on the homepage somewhere. "Play Anything". it opens the "Other Games" page, where we need to design a new dropdown for "built-in" games. ... i would like it to support basically every brawl related mod out there. vBrawl, P+, REX, REX raturdays, cobalt, etc. for vBrawl it should have the best codes. for P+ it should say "great for emissary". it handles downloading for you and enters you into a brawlback-style queue. ... i want a queue for all games but if it's buried and also conflicts with "Other Games" then im not sure it's of any use. ... we could also do a pre-installed game thing for them just for making rooms, and have the queue make a room for them and launch you into the first "queue-made" room. ... it has to supoprt any mod and also make it easy to push updates to these mods when they come out. there needs to be auto download functionality for it. maybe we wanna shrink the list of games or totally refactor it as having a lot of games is cluttered."_

Mockups (local, not in git): `run/design/play-anything/` (round 2) and `run/design/play-anything/round1/` (the files sections 3 and 4 name). They are drawn with the launcher's real components and styles at her window size (1264x711); the sidebar and the players rail are crops of the real launcher. `overview-other-games.png` and `overview-home.png` put the options side by side. The players, rooms, counts and most download sizes in them are made up; the games' names, releases and pictures are real.

---

## 0. Built (2026-12-02, round 6)

Sarah, on round 5: "i like the sidebar. i think it should float at smaller widths and be fixed at bigger widths. starred games above all. 3 sorting options: player count, a-z, and most recent. favorited at the top, always. buttons at the bottom of the sidebar should have text, like "Add Mod Folder" and "Add Game". should also show player count even when you don't have it downloaded. i think we can put deleting them just in a right click menu, on the mod, like, "right click ->" and it's "open game folder", and "Delete locally" (with a very basic confirmation of "delete REX?", "yes", "no") games should have a hollow star in the top right for unfavorited, that only shows up when the game is hovered, and you can hover the star and it goes gold, and click it to fav / unfav. you can implement. be sure to test the downloads for all the brawl mods in that they download correctly, and they work." Then, on the built sidebar's two Add buttons: "we could fit these on one line and ensure the sidebar is always exactly the width required to fit them."

This section is the current state: where an older section below differs, this one holds. Screenshots of the built page (the real components): `run/design/play-anything/built-*.png`; of the real launcher against the test store: `inapp-*.png`.

### What is built

**The page** (`pages/home/mods/`: `mods_view.tsx`, `game_panel.tsx`, `games_rail.tsx`, `game_items.ts`, `game_art.tsx`):

- The picked game's panel: its picture, name, release, star, pencil, Codes, and **Play** (Project+'s too is a search of its rooms, not Unranked), with "N in queue · N in game" under Play (what a download would be, for a game that is not here). While it downloads: the bar, "Downloading 412 MB / 973 MB", Cancel; Play goes on by itself when the download is whole.
- The public rooms under it, each with its game's picture. **Create room** is in their bar, after the room code box, as Home's: a room of the picked game (Project+ too: an Other Games room of it, as before this page). It was beside Play until 2026-12-02; the two took the panel's whole line with the sidebar open in the window's usual size. A room of a catalog game the player does not have says Join with the download mark and downloads the game first (rather than joining with another game on the same disc and taking the host's card). Brawlback's rooms are under ours, and only for a player who connected Brawlback.
- **The games sidebar** on the right. Open: every game's picture, name, release (or its download's size) and how many play it now, also for a game that is not downloaded. Closed: the pictures, the count in the corner. The open sidebar stands beside the rooms (remembered open or closed) only while the picked game's panel still has Play on its name's line with it there: both are measured, about 690 px of page in the game's font, so the window's usual size (1264 wide, both of the launcher's own columns open: 717 px of page) has it open. On a narrower page it is closed and opens over the rooms for one pick (Sarah, 2026-12-02: "the sidebar should float before the width forces play onto the next line", then, when that rule with Create room still in the panel closed it at the usual size, "it's weird how it's collapsed / floating by default at regular size"). Open, it is exactly as wide as its two buttons, "Add mod folder" and "Add game", on one line.
- **Who plays a game** is the players of the public rooms of it: a catalog game's by its card, downloaded or not; a game of the player's by the room list's own "Joins with" (a REX room whose card differs a little counts for the player's REX), or by the same title on another dump of the disc; the two built-in games only by rooms exactly theirs (`game_items.ts` `roomGame`; Sarah, 2026-12-02: "player count should show even when the game isn't downloaded"). "In queue" counts only rooms the game can join.
- No words under Project+'s name: "Great for Emissary" read as the recomp (Sarah, 2026-12-02: "we can get rid of that text").
- **Starred games first, always**; the rest by player count, A-Z or most recent (three small buttons; the most recent is the game last played from this page). The star is on the top left corner of the game's picture (the row's top right corner at first; Sarah, 2026-12-02: "star should be on the top left of the actual game icon"): gold on a starred game; hollow, and only while the row is hovered, on another; gold under the pointer.
- **Starred games first, always**, then the games on this computer above the ones to download (Sarah, 2026-12-02: "i think not-installed mods should go at the bottom of the list"), then the order picked.
- **A player's copy of a catalog game, file for file** (the catalog's card root and launcher, unchanged since they were checked), **is that game, used where its files are** (Sarah, 2026-12-02: "if a player adds a mod manually, and it's exactly identical to a built-in mod, it should be used and take its row. we can use the same folder too"): `installed.json` names the player's two files (`own`), nothing is downloaded or copied, and their game becomes the catalog's row with its id, codes and save. It is taken as soon as the launcher sees it (`Games.adoptOwnCopies`, whenever a game is added or checked). An update starts from their card (copied into `<games>/<id>/`, then only the chunks that differ; their files are left as they are). Delete locally deletes its two files, not the rest of their folder. A copy with another card or launcher stays their own (dashed frame). Earlier the same day, on her Rex Raturdays TE 1.1.1 added before the catalog had it: "it's the built in rex raturdays ... i'd rather just redownload it, i don't know why it's letting me edit a built-in mod".
- **A catalog game whose files are gone** (its folder or its files deleted outside the launcher, the player's own copy's or ours; Sarah, 2026-12-02: "we need some obvious ui if they decide to delete that folder. this ui flow is also probably important if they for some reason deleted the files that we internally store"): it stays among the player's games (not sorted down with the games to download), with a red mark on its picture in the closed sidebar, "Files are missing." under its name in the open one and on its panel, and Play downloads it again into `<games>/<id>/`. Delete locally takes it off the list. "Files are missing." is new wording, for Sarah's review.
- **A right click** on a game: "Play offline" (any game; Sarah's board, 2026-12-02: "you should be able to right click any game in the "other games" tab and click "Play Offline""); "Open game folder"; "Delete locally" for a downloaded game ("Delete REX?", No / Yes); "Remove" for a game the player added (off the list, its files stay). The two built-in games have Play offline and the folder. Under the items, after a line, a game on this computer shows its disc's hash in grey, not an item, as a room's row says it ("Brawl: 1a2b3c", "Disc: 9f8e7d"), so it can be held against a room's (Sarah's board, 2026-12-04: "after all the options, a separator, and then the disk hash, grey so its not a button"). None before the game is hashed.
  - **Play offline** needs no login and opens no room. Project+ is the sidebar's own Play offline (P+'s card, P+'s save). Any other game boots in the netplay Dolphin as a room would, without `--mods-room`, on the save its rooms play, `<User>/Saves/<16 hex>` (`ModsManager.playOffline`, `mods_args.ts`): a Wii game's store is laid out as a NAND, so it is the NAND (`-C Dolphin.General.NANDRootPath`; the User folder's NAND holds P+'s Brawl save, which a mod must not write), and a GameCube game's card is the store's `GC` folder (`Dolphin.Core.SlotA=8` + `GCIFolderAPathOverride`, used as it is; `GCIFolderAPath` would get a region folder added). The store then also holds the NAND's own files (`sys`, `shared2`, the title's TMD); rooms copy only the title's `data` in and out. A catalog game not on this computer downloads first; one a release behind plays what is here. A room's codes (the Codes dialog) and its controller choice are not applied: Dolphin plays its Controllers settings as they are. Tested 2026-12-02 with the installed v0.2.31 Dolphin in a scratch User folder: Brawl's title went into the store, Melee's card folder was made and read in the store, the User folder's `GC/USA/Card A` was never made.
- Home: an **Other Games** button beside the three Play buttons, over one row of four tiles of the games that are not Project+ (two rows at first; Sarah, 2026-12-02: "make "other games" one row, not two") (starred first, then by who plays), each with its count; the tooltip is "Any Wii / Gamecube Game"; a tile opens the page with that game picked (`pages/home/other_games_block/`).

**The games** (`dolphin/games/`: `catalog.ts`, `pack.ts`, `games.ts`; `tools/games/games.py`): section 6.2's one downloader and one publish tool, as written there, with these particulars:

- The catalog is `<site>/downloads/games/catalog.json` (`PPO_GAMES_CATALOG` overrides it in test mode). It is read at every start of the page and before every download. Until one is published there the page simply has no catalog games.
- A release's card is `card.index` (a hash and a place per 64 KiB chunk, SHA-256's first 16 bytes) and `card.pack.NNN` (each chunk raw-deflated on its own; all-zero chunks left out; the same bytes twice kept once; parts of at most 1.9 GB so a GitHub release can hold them). Making the card is one rule: hash the file that is there, fetch the chunks that differ by Range requests, check each, write it in place. A first install, an update and a download that stopped are the same code.
- A downloaded game lives in `<game files>/games/<id>/` (kept across launcher updates, moved with the game files) and is a game of the list on the Settings disc (`ModBuild.catalogId`), as the two built-in ones are.
- **A game starts from its makers' own save** (Sarah's board, 2026-12-03: "the built in brawl mods don't use the default save on first boot, so people get items on and stuff"). Every mod's Dolphin ships the Brawl save its netplay copies into each session (`Sys/NetplaySave`, else `Sys/Wii`, else `User/Wii`), with the mod's rules; our packs had only the launcher file and the card, so a game's first room made a new save with Brawl's own rules (items on). Now a catalog row has an optional `save` (`{file, bytes, sha256, files: [{name, bytes}]}`: the files of the title's `data` folder, one after another, raw-deflated as one file, about 150 KB; Cobalt X's 1 MB), always from our store, also for games we do not otherwise serve. `games.py save --store <store> --id <id> <makers' zip link | archive | Dolphin folder>` takes it out of the makers' download (Range requests for a zip, Deflate64 entries through 7-Zip; names lower case; files that are no save file's name, as Cobalt's dated `collect.vff` copies, left out). The launcher fetches it with the game into `<games>/<id>/save/data/` (`installed.json` `save`: its SHA-256), and at start for games installed before it (`Games.fetchSaves`); a save that fails is logged and the game plays without it. At each launch of a catalog game (room, join, offline) its save store (`<User>/Saves/<16 hex>/`) starts from it once, marked by `.catalog-save` in the store: a store without a save, and a store whose save was made before (the rooms of a launcher without this, items on: replaced once, the old one in `SaveBackups`). The player's own copy (`own`) keeps the save it came with. Saves as of 2026-12-03: REX, REX Raturdays TE (from 1.1.1's download: 1.2.0 is a card alone), Project M 3.6 Reload and Project+ All-Stars ship exactly P+'s `NetplaySave` (`c2dcb414...`); Brawl Minus, Cobalt X and Legacy TE their own. Old launchers ignore `save`.
- **A game's picture is the catalog's to say** (Sarah, 2026-12-02: "whatever generic abstraction we use to support these mods should allow the icon to be changed / customized"), so a wrong one is fixed in the store and no launcher release is needed:
  - a catalog game's own `art`: `games.py art --store <store> --id <id> --art <picture>` (or `publish --art`). The file's name in the store carries its hash, so a changed picture has a new address.
  - a mod the player added themselves (REX from its own download): the catalog's `icons`, a picture per launcher file by its SHA-256, as `known_builds.ts` names mods: `games.py icon --store <store> --launcher <file or sha256> --art <picture> [--name REX]`. Without a rule, a player's own copy of a catalog game (the same launcher file) has that game's picture; a rule comes first (REX Raturdays TE's launcher is REX's own offline launcher: REX has REX's picture, Raturdays its own).
  - else the disc's box art, then the disc mark. Project+ always has its logo.
- Disc box art: the store's `covers/<game ID>.png` (put there by `games.py covers`) when we serve one, else GameTDB's (`art.gametdb.com/wii/cover/<US|EN|JA|KO|ZH>/<game ID>.png`, Dolphin's own cover source; Sarah, 2026-12-02: "have the launcher ask gametdb for the disk image, unless we serve one from prod, then use that"). A disc holds no box art (a GameCube disc has a 96x32 banner, a Wii disc an animated channel banner), so the picture is fetched. GameTDB answers with a 30-day max-age, so Chromium's disk cache keeps it.
- `games.py fetch <link|archive|folder> <folder>` gets a build's two files (a shared Google Drive file, a GitHub asset, any direct link; 7-Zip unpacks zip with Deflate64, rar, 7z); `publish` packs them and writes the catalog row; `check` rebuilds every card from its pack; `serve` is a store on localhost for tests.

**Play** is the search of section 5 made on the player's side, with today's server: it joins a public room of **exactly that release** where **one player waits** alone (another search's two-seat room first), else opens a public room for two and waits in the game (Sarah, 2026-12-02: "play should only join rooms with 1 player", "we should only match people with builds on their exact version, and you shouldn't be able to enter queue without the latest build"). Exactly that release: the room's build hash and its card's root are the game's. A catalog game's are the catalog's current release (its launcher on the Brawl disc, its card), so Play and the counts know them before the download, and Play updates a game a release behind first; REX's offline rooms (the launcher REX Raturdays TE boots with too) are never Raturdays' search. "In queue" counts only those rooms. Never a room the player hosts (one their Dolphin left behind is still listed for a while). A join whose room is gone by then (before Dolphin starts, or Dolphin's join fails within a minute) opens the player's own search room instead.

**Two searches waiting alone become one room** (Sarah, 2026-12-02: "2 people alone in a room with an identical mod that specifically both launched through matchmaking should have one join the other"). The main process does it, not the page (the launcher's window is behind Dolphin's then, and the page's room list stops polling while it is hidden): while its search room is alone with its other slots closed, it reads the public rooms every 4 s; another lone two-seat room of exactly its game, listed for 3 s, and the room with the later code leaves and joins it (`search_room.ts` `searchMoveTarget`, `mods_manager.ts` `findSearchToJoin`). A search room is told by its shape (one player, two seats): a room someone made with Create room has four and is never moved into by itself. The move is only made when the other room is still there with a seat free and its card is the game's own (the join asks nothing); a join that fails opens the player's room again. The slot closing is in the main process too now, so it goes on with the page closed. Play that downloads first starts its room only if the page is still open when the download is whole (the download itself goes on; Sarah: "the download should probably continue when you leave and come back, but the play should not").

**Updates fetch only what changed**: with a card here already (an older release, or a download that stopped), our store comes first, which fetches only the chunks that differ; a makers' zip is the whole card again (one deflate stream cannot be read from the middle). So a game whose updates should be small needs its new release in our store as well as at its makers' link (`games.py source --host backup`, or `games.py mirror` on the server); the three GitHub games are `--host none` today, which is fine until their next release. Project+'s Play is that search too, and its counts are its whole-machine rooms' players only (Sarah's board, 2026-12-02: "we shouldn't show these numbers as like, real unranked numbers. this shouldn't queue you into unranked. this should just open a whole machine room, and count only whole machine players."); it had been Unranked, with Unranked's counts and Brawlback's button, which are gone from this page.

### Tested

| Mod | Its build, fetched from | Card | Pack | Downloaded by the launcher's code | Two players, 60 ms, random inputs |
|---|---|---|---|---|---|
| REX Raturdays TE 1.1.1 | her Google Drive link (zip, Deflate64) | 7.26 GB | 3.31 GB, 2 parts | card root matches | 3,456 frames, 0 desyncs |
| Project M 3.6 Reload Beta 0.2 | GitHub release zip | 2.10 GB | 1.81 GB | card root matches | 5,039 frames, 0 desyncs |
| Brawl Minus v5.1.5-1 | GitHub release zip | 2.15 GB | 1.02 GB | card root matches | 4,951 frames, 0 desyncs |
| Project+ All-Stars v1.1.6 | GitHub release zip | 2.10 GB | 1.78 GB | card root matches | 5,104 frames, 0 desyncs |
| Cobalt X 1.34 | her Google Drive link ("Cobalt 1.34.zip", a whole Dolphin with `SD.raw` beside it, 9.19 GB) | 8.59 GB | 7.27 GB, 4 parts | card root matches (484 s) | 5,097 frames, 0 desyncs |
| Legacy TE 2.5 | archive.org item `llegacy-te-2.5-dolphinwii`, `Legacy TE 2.5 [Dolphin].zip` (1.35 GB, a whole Dolphin; MD5 as archive.org lists it) | 2.15 GB | 1.24 GB, 1 part | card root matches, from archive.org (1,427 s) | 6,625 frames, 0 desyncs |
| REX Raturdays TE 1.2.0 BETA | her Google Drive link: the card alone (`1.2.0 BETA SD.raw`); its launcher from the link in the card's `README.md` | 5.61 GB | 3.99 GB, 3 parts | card root matches, from brawlonline.net (596 s) | 5,052 frames, 0 desyncs |

**REX Raturdays TE 1.2.0 BETA** (Sarah's board, 2026-12-02: "update rex raturdays to rex raturdays TE on prod and use this sd card https://drive.google.com/file/d/15xGNOYN1K_vjLdGSgUeWWyZPKP2yy3wg/view"). LIVE on prod 2026-12-03 04:30 UTC, in place of 1.1.1 (same id `rex-raturdays-te`, name, picture). Her link is the raw card (SHA-256 `c97cfc14...`, root `b87286c2...`), no zip, so the release is our store's copy only (no `sources`; the 1.1.1 zip on Drive is the old card). The card's `README.md` says it boots with its own launcher file, "REX Rauncher (Brawl Online).elf" (Drive file `1-nj6AsOSPYC34NdVy6QCdpgC9Mc7yKaj`, SHA-256 `cb0bba32...`): REX's offline Rauncher with one string changed, `sd:/rex_/RSBE01.GCT` to `sd:/rex_/NETPLAY.GCT` (12 bytes differ from 1.1.1's `5a8a5364...`), the card's netplay codeset (boot to the CSS, never write the save). With 1.1.1's launcher the card boots its offline codes instead. Packed on the server itself (`games.py publish`, the same zlib 1.3.1 as this PC: index and parts byte-identical to a pack made here), so nothing was uploaded but the launcher file; written to the site's catalog by `run/scratch/raturdays120_prod.py` (only Raturdays' entry and an `icons` rule for the new card, other entries untouched). 1.1.1's files stay on the server (`rex-raturdays-te/1.1.1/`, 3.3 GB) and its card rule stays in `icons` for players' own 1.1.1 copies. Harness: boot the launcher by a `.elf` name; as `launcher.bin` Dolphin never runs it and the session never starts.

**Legacy TE** (Sarah's board, 2026-12-02: "https://unofficialsmashlegacy.weebly.com/legacy-te.html let's support this as a built in other games mod as well"). Project M 3.6's tournament build, whose last release is 2.5 (2019; its team stopped in 2020 and took its downloads down). The page she linked is an unofficial mirror; its two MEGA links (Wii, Dolphin-Netplay) answer "file not found" (MEGA API error -9). The Dolphin build is on archive.org (uploaded 2022, MD5 `dbe1087d...` as listed): a plain deflate zip, so it is a `zip` source the launcher reads by Range requests (archive.org redirects to its storage server; `openRemoteZip` follows). Its launcher file is `Games/Launcher/Legacy TE Netplay.elf` (SHA-256 `4d85d47f...`), its card `User/Wii/sd.raw` (root `9e1b122a...`). Published as id `legacy-te`, "Legacy TE", release "2.5", picture the logo from the mirror site's Legacy TE channel image. archive.org gave one stream about 0.85 MB/s (the launcher's install took 24 minutes); eight parallel ranges about 10 MB/s. Its build's own `GameSettings/RSBE01.ini` only turns music off for netplay, nothing the catalog would need to carry.

- "Downloaded by the launcher's code": `games.store.e2e.test.ts` installs every game of the store over HTTP and compares each card's root (DolphinTool, as rooms compare cards) with the catalog's; all four in 337 s.
- "Two players": `harness/tools/machine_pace.py --mode pair` booting the downloaded launcher file and card on the Brawl disc.
- In the real launcher (the branch's build, a staging account, the test store): the page lists the four with their pictures and sizes; Play on Brawl Minus downloaded it, it became a game of the list, Dolphin started and its public room opened (`inapp-3-room-open.png`); Delete locally removed its files and took it off the list.
- Unit tests: the pack (whole from nothing, only what changed, parts, damaged bytes refused), the catalog (unsafe ids, names, sizes and addresses left out), the manager (install, update, cancel and go on, delete), the games list (counts, stars, the three orders, the room a search joins), the page and Home's block. The launcher's whole suite passes (1,727 tests).

**Not got:** REX's public release (its Google Drive file answered "Quota exceeded" today, its MediaFire mirror is behind a Cloudflare check): one `games.py fetch` and `publish` away once a file is in hand. Cobalt X came later the same day (the row above): in the catalog as "Cobalt X", release "1.34" (the file's own name is "Cobalt 1.34"), both changed by publishing again.

### Not built, and what is needed to go live

1. **The store has to be put somewhere.** A test store with the five games is at `E:\brawl-online-testing\play-anything\store` (15.2 GB with Cobalt X, ready to upload as it is; staging serves it, docs/staging.md). The launcher looks for `https://brawlonline.net/downloads/games/catalog.json`; the catalog's file addresses may be beside it or absolute, so the packs can be on the site, in releases of a GitHub repository of ours, or in a bucket. The server's `/` has 33 GB free and `/data` 9.9 GB (2026-12-02), so the site itself is the tightest of the three.
2. ~~A search is two-sided only by luck of timing.~~ Built on the player's side (above): two lone search rooms of a game become one within about 10 s. Tested 2026-12-02 with two launchers of this build against staging pressing Play on Project+ at the same moment: both opened rooms, both closed to two seats, and 9 s later the later code's left and joined the other: one room of two at 23 s. Section 5's server step would still make it instant.
3. **Boot to the character select screen** is whatever each build's launcher file does today; the publish step's check and card patch (section 0-4) are not written.
4. The catalog's own per-game Dolphin settings (REX ships `MMU = True`) are not carried.
5. The page and the sidebar are still named "Other Games" (the names question of round 3 is open); Home's button carries the page's name.

### 0.3 Downloading from the mods' official links (checked 2026-12-02; built the same day, see "Built" below)

Sarah, 2026-12-02: "check what it would take to get them all downloaded from their official release links. i think i'd generally prefer that whenever possible."

Each official archive was read by Range requests (its zip directory, or REX's RAR headers) without downloading it:

| Game | Official file | Card entry in it | Packing | Card bytes to fetch (our pack) |
|---|---|---|---|---|
| Project M 3.6 Reload Beta 0.2 | GitHub `AeonSSB/Project-M-Reload-Dolphin` `v3.6R_Beta_0.2`, `Project-M-Reload-Dolphin.Windows.zip` (1.83 GB) | `Project-M-Reload-Dolphin.Windows/user/Wii/sd.raw` | deflate | 1,803 MB (1,810 MB) |
| Brawl Minus v5.1.5-1 | GitHub `MinuseryGames/Minusery-Dolphin` `v5.1.5-1`, `Minusery-Dolphin-v5.1.5-1-Windows.zip` (1.17 GB) | `Brawl Minus v5.1.5-1 Windows Dolphin/User/Wii/sd.raw` | deflate | 1,010 MB (1,021 MB) |
| Project+ All-Stars v1.1.6 | GitHub `ilikepizza107/Project-Plus-All-Stars-Dolphin` `ASv1.1.6`, `Project.Plus.All.Stars.v1.1.6.Dolphin.Windows.zip` (1.79 GB) | `user/Wii/sd.raw` | deflate | 1,770 MB (1,777 MB) |
| Cobalt X 1.34 | Google Drive file `1RyNZsZ6WK5FJEFzykf6e3zxlJ_U9cya4`, `Cobalt 1.34.zip` (9.19 GB) | `SD.raw` | deflate | 7,265 MB (7.27 GB) |
| REX Raturdays TE 1.1.1 | Google Drive file `1VuRYvQGlbaDijjP5u0a7nOYFQDwOBQPx` (5.78 GB zip) | `Rex Raturdays TE 1.1.1/user/Wii/sd.raw` | **Deflate64** (zip method 9) | 3,672 MB (3,307 MB) |
| REX 0½ Hotfix 1 (not in the store) | Google Drive file `1H3Rx4mLDNmPnkg1tAXixdeOA_VZlF549`, `REX Release 0½ Hotfix 1 - Dolphin.rar` (8.42 GB; it answered this time) | not reached: Drive answered 503 after a few hundred header reads | **RAR5**, not solid, method 3 | ? |

The launcher files are small entries of the same archives, packed the same way as each archive's card. The card entries are the published cards' sizes byte for byte: the store was made from these same files.

What it takes:

- **The three GitHub games and Cobalt X: little new code.** `remote_zip.ts` already does this for Project+'s card (`ensureCard`): read the directory, Range-fetch one entry's packed bytes into a file that resumes, inflate it, check it. The catalog row gets a `source` (the address, the two entry names, the archive's size) beside or instead of `card.pack`; the launcher takes the card and the launcher file from it and checks them against what we publish (`card.index`, under 2 MB, or the card's SHA-256). About the same bytes as our pack.
- **Raturdays needs a Deflate64 inflater.** Node's zlib, Windows' own `tar.exe` (libarchive 3.7.7, tried: "Unsupported ZIP compression method (9: deflation-64-bit)") and Dolphin's externals (zlib-ng, minizip-ng) cannot. Either a small TypeScript port of zlib's `contrib/infback9`, or 7-Zip.
- **REX needs a RAR5 decoder:** 7-Zip bundled for Windows, macOS and Linux (signed with the launcher), fed the whole 8.4 GB, or a small archive made of the RAR's own headers around the one Range-fetched entry. Windows' and macOS' `tar` (libarchive) read RAR5; Linux has nothing by default. REX has never been through the sync test.
- **A launcher release**, as for any downloader change. A mod's later releases stay catalog-only.

What is lost against our packs:

- **Updates fetch the whole card** (1 to 7 GB) instead of the chunks that changed.
- **Disk at install:** the packed entry and the card side by side (Cobalt X: 7.3 + 8.6 GB), unless the inflate runs during the download.
- **Google Drive is not dependable.** REX's public file answered "Quota exceeded" earlier on 2026-12-02 and worked later; Drive answered 503 to this check after a few hundred requests. The quota is per file and shared with the mod's own players, so sending ours there can lock theirs out too. A Drive file can be replaced in place under the same address; the check then fails until we publish again. GitHub release assets have none of this.

**Built** (e6c928ed4, 38d7b111c). Sarah, on the above: "whatever abstraction we use to catalog these games should be flexible to whether it's fully not hosted by us or if we host a backup or if we always serve it. i agree with your recommendations. download errors should seamlessly fall back to our download, or show a notification toast with the failure if not."

- **The catalog says it game by game.** A game's `sources` are its makers' zips (`{kind: "zip", url, bytes, launcher, card, downloadBytes}`: the archive's address and size, the two entries' paths, what an install fetches). Three shapes: `sources` only (no `launcher.file`, no `card.parts`: not served by us; our `card.index` stays, under 2 MB, to check the download against); `sources` and the store's files (our store is the backup); the store's files only (as before). A source kind the launcher does not know (a later `rar`) is skipped and the rest stay. Launchers released before this skip a game with no store files and use the store for one that has both.
- **The launcher tries the makers' downloads in order, our store last** (`games.ts` `fromSource` / `fromStore`). From a zip it reads the directory and the two entries by Range requests (`remote_zip.ts`), checks the launcher file by SHA-256 and the card chunk by chunk against `card.index`. Any failure goes on to the next download without a word: Google Drive's quota page, a zip whose size changed, an entry that is not the catalog's, no disk room for the packed card beside the card (the store needs less), a download that stopped three times without getting further. Our store, after a makers' download gave a wrong card, keeps its right chunks and fetches the rest. Only the last download's failure reaches the player: on the game's panel as before, and as a toast ("REX Raturdays TE: ...", `use_games.ts`), since a download can start from a room or Home.
- **Deflate64** (`inflate64.ts`): a streaming decoder after zlib's `contrib/infback9` and puff.c, about 113 MB/s. Its unit test unpacks a 7-Zip Deflate64 stream (`fixtures/deflate64.bin`) in pieces of 1 byte to 64 KiB.
- **The panel** says "Unpacking… N%" while a downloaded card unpacks (new string, for Sarah's review); the download size shown is the first download's (`gameDownloadBytes`).
- **`games.py source --store <dir> --id <id> --official <link> --host none|backup|always`** sets a game's downloads after checking each zip's two entries by CRC-32 against the published launcher file and card; `--host always` takes the sources out again; `none` takes the store's files out of the catalog (the pack stays in the local store, so `backup` puts them back without packing again). `publish` writes a release without sources: run `source` after it for each new release.
- **REX's public release** (the RAR) is not done: it needs a RAR5 decoder, so its makers' download cannot be a source yet.
- **A makers' card as a plain file** (2026-12-07, vBrawl: its repo djpvstv/vBrawl publishes `vBrawl_V4.raw` itself as a release asset, no archive): source kind `card` (`{kind: "card", url, bytes}`, `bytes` the card's). The launcher fetches it as it fetches our pack, chunk by chunk by Range requests against `card.index` (`pack.ts` `plainCardIndex`: each chunk where it is on the card, stored), so the chunks the card here already has are not fetched: vBrawl 0.0.6 to 0.0.7 cost 2.0 MB from github.com, not 0.70 GB. So a `card` source goes first on an update too, before our store. The launcher file comes from our store (`launcher.file`; a `card` source without one is dropped): with `--host none` the catalog keeps our launcher file and drops only the pack. `games.py source --official <link>` takes a link whose file is the card's size (and not a `.zip`) for a card file, and checks it whole, chunk by chunk, against the published index. Launchers from before `card` sources skip the source: they install from our store when it is the backup, and leave the game out with `--host none` (to them a launcher file without a pack is half a store).

Set and checked 2026-12-02 on a copy of the test store (`E:\brawl-online-testing\official-links\store`, hard links to the play-anything store's files, its own catalog.json): Brawl Minus, Project M 3.6 Reload and Project+ All-Stars from their GitHub zips, `--host none`; REX Raturdays TE and Cobalt X from their Drive files, `--host backup`. All five zips' entries matched the published files by CRC-32. Then `games.store.e2e.test.ts` against that catalog (served by `games.py serve`) installed all five by the launcher's code from the makers' downloads, each card's root by DolphinTool the catalog's: REX Raturdays TE from Drive, Deflate64, 3.67 GB in 568 s; Project M 3.6 Reload from GitHub, 1.80 GB in 194 s; Brawl Minus, Project+ All-Stars (GitHub) and Cobalt X (Drive, 7.27 GB) in 1,163 s together. One run stopped on this PC's loopback stalls (the local store's index, not a makers' download) and was run again for the games left.

**Live on the site, 2026-12-02** (Sarah: "for things like drive that are sometimes unreliable we can keep the server dist as the fallback. we can remove anything hosted on prod that has a reliable download permalink i think?"; earlier: "rather than upload files to the server, can we just ssh to the server and download the files from the original links?"):

| Game | Site's catalog | On the server |
|---|---|---|
| Brawl Minus, Project M 3.6 Reload, Project+ All-Stars | GitHub release zip only | `card.index` only (Brawl Minus's copy and All-Stars' half-uploaded one deleted) |
| REX Raturdays TE | Drive, our copy behind it | its pack (uploaded from this PC: Deflate64, which `mirror` cannot unpack) |
| Cobalt X | Drive, our copy behind it | its pack, made on the server by `games.py mirror` from the Drive file in about 4 minutes (the upload would have taken 2.5 hours), byte for byte the tested one |
| REX 0½ Hotfix 1 (added later that day) | our copy; its official RAR on Drive listed as a `rar` source, which today's launcher skips | its pack, made on the server from the RAR (see below) |

**REX** (Sarah, 2026-12-02: "https://www.rexbuild.site/downloads rex should be here. we can probably deploy this on prod now with whatever permalink you can find on this site", then "you probs have to figure out how to extract it and use it first"). The site's "PC (Primary)" is the Google Drive file `1H3Rx4mLDNmPnkg1tAXixdeOA_VZlF549`, `REX Release 0½ Hotfix 1 - Dolphin.rar` (8,417,319,411 bytes, RAR5, not solid); "Mirror A" (MediaFire) is behind a Cloudflare check and the commented-out "Mirror B" (SharePoint) answers a sign-in page. Drive refused the file whole ("Quota exceeded", also for `bytes=N-`) while serving it in bounded ranges, until each address had had about 3 GB that day (`games.py` downloads in 256 MB ranges since c911e60cf); Sarah downloaded it in her browser (the same SHA-256 as Drive's, `630932b7...`). Its netplay launcher is REX's known one (SHA-256 `405d964a...`); its card is 8.59 GB, root `e78976e6...`, our pack 7.35 GB in 4 parts. Its makers' `ID-REX Netplay Launcher.ini` sets `MMU = True` and `CPUThread = True`; the catalog does not carry Dolphin settings yet, and two machines at 60 ms with random inputs ran 6,825 frames with 0 desyncs without them (a launcher file booted by the harness must keep its `.elf` name: as `launcher.bin` Dolphin does not boot it). The server's Debian 7-Zip lists RAR but has no RAR decoder ("Unsupported Method"): 7-Zip's own Linux build (`7zz` 25.01, from 7-zip.org, in a scratch folder, deleted after) unpacked the card into `run/scratch/official-links/pack_stdin.py` with the RAR in `/data/runners` (writable, `/` too full for both), and the pack came out byte for byte the tested one. The launcher's code then installed REX from the live catalog with its card's root right (7.35 GB in 50 minutes, about 2.5 MB/s, with other tests loading this PC).

Brawl Minus went GitHub-only once launcher 0.2.26 (eda96e5d6, the first release with this code) was the update feed's: a launcher before it lists only the games our store serves, so 0.2.25 and older see REX Raturdays TE and Cobalt X alone. The launcher's code installed Brawl Minus from the live catalog (index from the site, files from GitHub) with its card's root right. A later release of a mod: `games.py publish` it into the local store, `games.py source` for its links, then for a Drive game `games.py mirror` on the server; the site's catalog was written by `run/scratch/official-links/prod_catalog.py` (checks every file an entry names on the server first).

## 0-5. Round 5: Sarah's notes on round 4 (2026-12-02)

Mockups: `run/design/play-anything/V-*.png`, `X-*.png`, `overview-round5.png`, `overview-round5-narrow-window.png` (earlier rounds in `round1/` .. `round4/`). This section is the current state; where an older section differs, this one holds.

| She said | So |
|---|---|
| "i do like the list, one row maximum." | The tiles are one row, never two. The row is one tile high and shows as many tiles as fit; no tile is ever cut in half; three dots at its end open the dropdown, which has every game. A wider window shows more tiles, a narrower one fewer. |
| "but i also do like the dropdown, and i feel like the icons don't explain enough on their own ... it's weird not having the names-- idk if the icons will be reliably distinguishable enough." | **The dropdown is back, over the row** (`V-1-row-and-dropdown.png`): the picked game's name in a box with a caret, as in rounds 1 to 3. Its menu is every game by its whole name with its release, its players or its download size, a star to pin it to the front, the order's two icons, and Add game / Add mod folder (`V-2-dropdown-open.png`). **Each tile has its name under it**, without the region and revision in brackets ("Mario Kart Wii (USA)" reads "Mario Kart Wii"); the whole name is in the dropdown, the tooltip and the panel. |
| "we could take from something like windows file explorer where you can do like, just tiles, scrollable, or a 2d grid of tiles, or maybe a list." | The two are both there without a view switch: the row is the tiles, the dropdown is the list. |
| "we could have a sidebar where it's all the icons, and then it expands out to show all the games???" | Mocked as a second layout (`X-1-sidebar-closed.png`, `X-2-sidebar-open.png`): the games are a rail on the right of the rooms; closed it is their pictures with the counts, open it is their names (the double arrow the players rail has). It shows every name at once, but open it takes a third of the rooms' width, and it stands beside the players rail. |
| "all this content also needs to rearrange safely and as nicely as possible when the window is not as wide, like it's resized smaller." | Section 0.2, with both layouts at 1150 and at 980 wide (`V-4-window-1150-wide.png`, `V-5-window-980-wide.png`, `V-6-dropdown-at-980.png`, `X-3-sidebar-closed-at-980.png`, `X-4-sidebar-open-at-980.png`). |

**Still open**

1. The row with the dropdown (recommended: the rooms keep the page's width at every size) or the sidebar of games?
2. From before: the order (stars first, then by players; the two-icon control); where published games are kept (section 6.2); the two pages' names; Project+'s Play here = Unranked; a search room of two or up to four.

### 0.2 Narrow windows

The page is narrowest at 491 px: the smallest window (980) with the players rail held open. At 1150 it is 661, at Sarah's own size 775, and wider with the rail or the sidebar folded. What gives way, in this order, with nothing cut off at any width:

1. **The row of tiles** shows fewer (7 at 775, 6 at 661, 4 at 491); the dots and the dropdown always have the rest.
2. **Create room and Play** go under the game's name as one line, right-aligned, when they no longer fit beside it (a page under about 640 px). The counts stay under Play.
3. **The dropdown's menu** is two columns (Built in, Your games) down to a page of about 620 px and one column under that, scrolling inside itself; it is never wider than the panel.
4. **The page's head**: the Controller menu goes under the title.
5. **A room's row** already wraps its name and keeps its count and Join on the first line; the Brawlback rows are the same rows.
6. The sidebar layout, if chosen: the rail folds itself under about 700 px of page, and opened there it lies over the rooms instead of squeezing them (side by side the rooms would be 170 px wide).

To build these as container queries on the page (as the page's CSS does today), not on the window's width, so they hold whatever the two side rails do.

## 0-4. Round 4: Sarah's notes on round 3 (2026-12-02)

Mockups: `run/design/play-anything/U-*.png`, `overview-round4.png` (earlier rounds in `round1/`, `round2/`, `round3/`; this round's first try with bigger cards in `round4-bigger-cards/`). This section is the current state; where an older section differs, this one holds.

| She said | So |
|---|---|
| "i don't like the subspace emissary queue or anythin. i think we can leave it out and just boot brawl mods to the css." | No Subspace Emissary anywhere. A Brawl build's Play lands on the character select screen: checked for each build when it is published (most netplay launchers do it already); where one does not, the publish step patches the card's boot code before it is uploaded, so every player has the same card (as Project Punch's card patch does today). |
| "i do think we should show off all the games available better than just a dropdown." then, mid-round: "the cards that display all the games can't take up too much room, though. public rooms still needs to be the focus" | **The dropdown is gone; every game is a small tile in the picked game's own panel**, the tiles Home's Play Anything block has: the picture, how many are in it in the corner, a download mark if it is not on this computer; its name is its tooltip and, once clicked, the panel's line (`U-1-tiles-in-the-panel.png`, `U-3-a-tile-not-downloaded.png`). Eleven games are one row; 24 are two (`U-2-with-24-games.png`); the row wraps in a narrow window (`U-8-narrow-window.png`). The public rooms keep the page's whole width under the panel. Second layout: the same tiles in a narrow column on the right, the rooms two thirds (`U-6-games-in-a-narrow-column.png`). |
| "could sort by player count, or name, or maybe you can add / star favorite games to the top. we could add maybe a subtle tiny sorting gizmo somewhere. or we could skip all that and allow dragging the games around. depends." | Mocked: **starred games first** (the star beside the picked game's name; a small star on its tile), the rest **by how many are in each**, and a two-icon control at the end of the tiles for players or name (`U-4-ordered-by-name.png`); no words. Dragging was tried on the bigger cards (`round4-bigger-cards/T-4-dragged-into-order.png`); on 40 px tiles a star is the easier target, and an order by players keeps the live games in front without the player doing anything. Question 2. |
| "our generic abstraction for like, game downloads should support updates. i should be able to push updates without a launcher push / version bump. not sure if it needs generic downloaders for every type of distribution or whatever." | Section 6.2: the launcher gets **one** downloader; the many formats are handled once, by the publish tool. |

**Still open**

1. Tiles in the panel (recommended) or in a narrow column?
2. The order: stars first then by players, with the two-icon control (mocked), or without the control, or dragging?
3. Where the published games are kept (section 6.2): a GitHub repository's releases of our own, or a storage bucket.
4. From before, unanswered: the two pages' names (round 3: Project+'s wordmark for "Play", "Other Games" kept?); the bin and size beside the picked game instead of a settings page; Project+'s Play on this page = Unranked; a search room of two, or up to four for REX.

## 0a. Round 3: Sarah's notes on round 2 (2026-12-02)

Mockups: `run/design/play-anything/S-*.png`, `names-*.png`, `overview-round3.png` (round 2's are in `round2/`, round 1's in `round1/`). This section is the current state; "Round 2" below it is kept for the record, and where the two differ this one holds.

| She said | So |
|---|---|
| "i like "play anything" with the two rows of games." | Home: the button on the side of the three Play buttons over two rows of four tiles. Decided. |
| "brawlback games doesnt need to be collapsed, but definitely can be like, below all the brawlonline rooms, and you can scroll to them, and only when you're integrated with brawl online." | Brawlback's rooms are rows under ours in the one list, under a plain line with their mark and name; no fold (`S-1-page.png`, scrolled: `S-2-scrolled-to-brawlback.png`). A player who has not connected Brawlback sees nothing of it on this page (`S-6-not-connected-to-brawlback.png`); connecting stays in Settings > Add-ons and behind Home's Brawlback button. (Read as "only when you're integrated with Brawlback".) |
| ""subspace emissary" is weird because some people play it in brawl and some play it in P+. it's interesting in theory to launch straight into the subspace emissary queue, but idk if it makes sense as its own game. it would also work for all brawl mods, presumably." | It is no game in the list. One mockup tries it as what it is, a mode of every Brawl build: a second button under Play in the picked game's panel, "Subspace Emissary" (Brawl's own name for it) with its own counts (`S-4-subspace-as-second-search.png`, Project+: `S-5-project-plus.png`). The two buttons are Home's (one under another, counts beside), and Create room moved to the rooms' bar, where Home has it. Without it the panel has the one Play (`S-1-page.png`). Question 2. |
| "pm 3.6 can be replaced with pm 3.6R i think? i believe it's more popular" | Done: Project M 3.6 Reload (section 0.1). |
| "i dont like "Play Anything". not sure what i do like. maybe "Play" could be "Project+". maybe in stylized font like the P+ logo. then we could name play anything to something else, idk. the distinction would make sense?" | Mocked: the sidebar's first item as Project+'s own wordmark, and seven second names beside it (`names-sidebar.png`). With "Project+" above it, "Other Games" explains itself, so it may not need a new name at all: `names-1-home.png`, `names-1-page.png` (Home's side button then says "Other Games"). As plain text instead of the wordmark: `names-2-home-as-text.png`. With "Wii / GameCube": `names-3-home.png`, `names-3-page.png`. Question 1. |
| "raturdays dl. https://drive.google.com/file/d/1VuRYvQGlbaDijjP5u0a7nOYFQDwOBQPx/view." | It is a build of its own, "Rex Raturdays TE 1.1.1": section 0.1 has what is in it, its catalog entry, and what the link taught about downloading. |
| "you can also google around and find other popular brawl mods." | Section 0.1. |

**Still open**

1. The two names. Proposed: Project+'s wordmark for "Play", and "Other Games" kept (button, sidebar, title). Or another second name from `names-sidebar.png`, or her own.
2. Subspace Emissary as a second button in a Brawl build's panel (mocked), or left out for now.
3. From before, unanswered: the bin and size under the picker instead of a settings page; Project+'s Play on this page = Unranked; a search room of two, or up to four for REX.

### 0.1 What the link and a second search found (2026-12-02)

**REX Raturdays TE 1.1.1** (her link, a Google Drive file):

- `Rex Raturdays TE 1.1.1.zip`, 5,776,240,942 bytes, 15,492 entries: a whole Dolphin folder (`Rolphin.exe`), 2.2 GB of HD textures under `user/Load`, and the two files a room needs: `user/Launcher/REX Rauncher.elf` (1,602,500 bytes) and `user/Wii/sd.raw` (7,258,767,360 bytes; 3,672,471,592 packed).
- **Its launcher is REX's own**: SHA-256 `5a8a5364e60aca38f06846bf1ba38dd68a8b3a54f1a4dd0005a2e62a8bcb9048`, the file `known_builds.ts` names "REX 0½ Hotfix 1 (offline launcher)". Only the card differs: root `95fc060927e0d6ae5ab646a3ea893f7e99506a55d6bd6a93045044c3761fe52a` (`DolphinTool sdhash`). So a game cannot be told by its launcher alone; the catalog's pair (launcher, card root) tells REX from Raturdays TE, and today's list would call a hand-added Raturdays TE "REX 0½ Hotfix 1 (offline launcher)".
- **Google Drive can be downloaded by a program after all.** A shared file's address `https://drive.usercontent.google.com/download?id=<id>&export=download&confirm=t` answers Range requests with the file's size, without a token (tried on this file: 5.8 GB at about 8 MB/s). So the launcher can read the zip's directory and fetch only the launcher and the card, 3.7 GB instead of 5.8, as it does for Brawlback's zip. A Drive folder, MediaFire and MEGA still cannot.
- **But this zip is packed with Deflate64** (zip method 9), which the launcher's zip reader (`remote_zip.ts`: methods 0 and 8), Node's zlib and the two zip libraries the launcher has cannot unpack. 7-Zip unpacked it here in 3.5 minutes. Section 6.1's Unpack step needs one of: a Deflate64 inflater the stream can be piped through (zlib's `contrib/infback9`, public domain, as a DolphinTool subcommand: the launcher ships DolphinTool on every platform and already asks it for `sdhash`), which keeps the 3.7 GB partial download; or a bundled 7-Zip, which also reads `.7z` and `.rar` but needs the whole 5.8 GB on disk first. Both are small; the first is the better fit for zips, the second is needed anyway the day a link is a `.7z` or `.rar` (the SG build, Combo Mode and REX's public release are).
- Its makers ship `user/GameSettings/ID-REX Netplay Launcher.ini` with `MMU = True`. A catalog entry should be able to carry such settings, since a room pins them for every player.

Its entry, with real values:

```jsonc
{
  "id": "rex-raturdays-te", "name": "REX Raturdays TE", "release": "1.1.1", "disc": "RSBE01",
  "launcher": { "sha256": "5a8a5364e60aca38f06846bf1ba38dd68a8b3a54f1a4dd0005a2e62a8bcb9048", "bytes": 1602500 },
  "sdCard": { "root": "95fc060927e0d6ae5ab646a3ea893f7e99506a55d6bd6a93045044c3761fe52a", "bytes": 7258767360 },
  "install": {
    "from": [ { "kind": "google-drive", "id": "1VuRYvQGlbaDijjP5u0a7nOYFQDwOBQPx", "bytes": 5776240942 } ],
    "unpack": "zip",
    "take": { "launcher": "*/user/Launcher/REX Rauncher.elf", "sdCard": "*/user/Wii/sd.raw" }
  }
}
```

The two files are kept in `E:\brawl-online-testing\play-anything\raturdays-files` for the installer's first test; delete them when it is built.

**Project M 3.6R is "Project M 3.6 Reload"**: Project M 3.6's gameplay rebuilt on Project+'s engine and Dolphin (GitHub `AeonSSB/Project-M-Reload-Dolphin`, `v3.6R_Beta_0.2`, 2026-10-20; `Project-M-Reload-Dolphin.Windows.zip` 1,828,035,342 bytes with a 2,097,152,000-byte `sd.raw` and `Project M Reload Netplay Launcher.elf`). Direct links, so it can be a built-in game today. The one recurring online Project M series on start.gg, "Fryday" (weekly, 2 to 11 entrants), requires it and already plays it on Brawl Online ("Se utiliza la versión más reciente de Project M 3.6 Reload ... en Brawl Online").

**What is played**, by start.gg events from 2026-09-01 to 12-01 (tournaments / entrants; online ones):

| Mod | Events | Where its Dolphin build is |
|---|---|---|
| Project+ | 581 / 5,186; 48 online | GitHub (built in) |
| vBrawl | 136 / 1,134, mostly offline side events; 12 online | the Brawl disc and codes (built in) |
| REX | 25 / 275; 15 online. Raturdays: 44 weeklies in 2026, 8 to 28 entrants | Drive file, MediaFire (`.rar`) |
| Project M 3.6 / 3.6 Reload | 15 / 92; 13 online, all on 3.6 Reload | GitHub zip |
| Cobalt X | its weekly "Sapphire Sanctum": 8 events, 75 entrants | Drive / Discord (link to come) |
| Brawl Minus | 2 offline side events, none online | GitHub zip |

Also worth an entry, all direct GitHub downloads: **Project+ All-Stars** v1.1.6 (`ilikepizza107/Project-Plus-All-Stars-Dolphin`, 1.8 GB zip; 348 downloads), **IL Project+** v4.0.0 (same repo; 380), **Ontario Project+** (`FlowerGirlSmug/Project-Plus-Dolphin`, its card is 2.4 GB) and the **SG Build** (same repo, `.7z`). Others found: Combo Mode v1.2.1 (2026-11-01, MediaFire `.7z`), Smash 2 v2.0 Beta (GameBanana zip, untouched since 2020), Smash 1 (GameBanana / MediaFire `.7z`), and a dozen roster builds on Drive, MEGA or MediaFire folders (Project Horizon, Legacy MP+, Smash 128, ...).

**Subspace Emissary**: Project M's line keeps it "mostly functional"; Project M 3.6 Reload ships Subspace save slots in its netplay save; Project+ Ex has a "Subspace Emissary Ex" system. No Gecko code that boots straight into it was found, so "launch straight into the subspace emissary queue" would start as a search for a partner who lands on the same menus, not a boot into the mode.

## 0b. Round 2: Sarah's notes on the first mockups (2026-12-02)

Her words, and what each changed. The round 1 mockups are in `run/design/play-anything/round1/`; round 2's are `R-*.png`, `home-side-*.png` and `overview-round2.png`. Sections 3 and 4 below describe round 1 and are kept for the record.

| She said | So |
|---|---|
| "C-1-game-page looks weird with the list on the left." "the shelf games are weird because it doesn't scale well to more games, and the space below is misused." | **The picker (A) is the page.** B and C are dropped. |
| "i like the game disk thumbnails for sure." | Box art for every disc, in the menu, the panel and the room rows. |
| "i like the queue counts rather than an eta." | Under Play: "N in queue · N in game" for every game, Project+ too (`R-4-project-plus.png`). Home's Unranked and Ranked rows keep their ETA until she says otherwise. |
| "brawlback's rooms should get less of a spotlight i think." | No box and no column of their own: the room list is one column, and Brawlback's rooms are rows at its end under one line (their mark, "Brawlback", how many) that folds (`R-1-page.png` open, `R-2-brawlback-folded.png` folded). Connect account and Set up go on that line. |
| "wii / gcn games, and subspace emissary, are the most used parts from other games. most people don't even know that subspace is playable." | **Subspace Emissary is a built-in game of its own** (`R-3-menu-open.png`, `R-5-subspace-emissary.png`): the Brawl disc under its own name and picture, with its own count, so it can be found. It is first among Home's tiles. |
| "i wonder if "Other Games" is a bit like, not very obvious as a name." | Open. One mockup tries the Home button's own words for the page and the sidebar (`R-9-named-play-anything.png`, `home-side-4-named-play-anything.png`): one name for one thing. Question 1 below. |
| "i like the fourth button, we could feature other mods that aren't P+ as tiles, so it's more obvious. but four buttons in a row looks weird. it's a lot of options. i like the fourth button on the side a bit more. it should have a tooltip that just says "Any Wii / Gamecube Game"." | Home: Play Anything is on the side of the three buttons, over tiles of the games that are not Project+, each with how many are in it; a tile opens the page with that game picked. Two rows of four (`home-side-1-tiles.png`, with the tooltip `home-side-2-tooltip.png`) or one row of four that keeps the panel's height (`home-side-3-one-row.png`). |
| "we would have to decide if these additional games get settings menus to manage their space / uninstall them or if there's room in our ui design to fit like, a trash icon, or something." | Proposed: no settings page. Under the picker, a downloaded built-in game shows what it takes ("5.8 GB") and the bin the player's own games already have (`R-1-page.png`): the bin deletes its files and the game goes back to "downloads 5.8 GB" in the menu. Project+, Brawl and Subspace Emissary have no bin (they are the Settings disc and the launcher's own files). Question 3. |
| "i'll have to get you the dl links eventually. we should have some reusable abstraction for how each game is downloaded and extracted, as they could all be in different formats." | Section 6.1. |
| "i have grace from all the devs of all the teams, cobalt dev szion loves brawl online." | The mods may be fetched and mirrored; old question 5 is only "from where", which her links answer. |

**Still open**

1. The page's name: keep "Other Games", or "Play Anything" for the button, the sidebar and the title (the mockup), or other words of hers.
2. Brawlback's line: folded or open the first time?
3. The bin and the size under the picker, as mocked, or a settings page?
4. Home's tiles: two rows of eight or one row of four, and which games (mocked: Subspace Emissary, Brawl, REX, Cobalt X, Brawl Minus, Project M, then the two most played of the player's own).
5. From round 1, unanswered: Project+'s Play on this page = Unranked? A search room of two, or up to four for REX? Is "REX Raturdays" a build of its own?

## 1. What the numbers say

- **Other Games is already a quarter to a half of all rooms.** Rooms opened per day on prod, 2026-11-25 to 12-01 (mm's "mod room created" and "room created" lines): 146 to 375 Other Games rooms against 286 to 424 Project+ rooms; on two of the seven days Other Games had more. A button for it on Home is not a side feature. (mm does not log which game a room plays, so there are no numbers per game; the search's counts would give them.)
- **The page today gives half its width to a list that holds hashes and file names** (`00-today-other-games.png`): each of the player's games is a block of three lines with its disc hash, its SD card hash, its file names, Host, Codes and a Public switch. Seven games fill two screens.
- **Only three mods can be downloaded by a program today.** Where each mod's Dolphin build lives (looked up 2026-12-02):

| Mod | Latest | Where its Dolphin build is | A launcher can fetch it |
|---|---|---|---|
| Project+ | v3.2.1 (2026-10-19) | GitHub Releases (`Project-Plus-Development-Team/PPlusReleases`, a plain `sd.raw`) | yes (we do already) |
| vBrawl (Brawl + netplay codes) | V3 (2022); Brawlback ships a V4 card | GitHub Releases (`Brawlback-Team/vBrawlLauncherReleases`); for us it is the built-in Brawl with the recommended codes, no download | yes |
| Brawl Minus | v5.1.5-1 (2026-11-07) | GitHub Releases (`MinuseryGames/Minusery-Dolphin`, ~1.1 GB) and its own file index | yes |
| Project+ Ex | v1.8 (2026-10-26) | GitHub for the Wii zips; the Dolphin build and `sd.raw` on MEGA (over GitHub's 2 GB limit) | partly |
| REX | Release 0½ Hotfix 1 | its site, which links Google Drive, MediaFire and SharePoint (`.rar`, several GB) | no: needs a mirror |
| Cobalt X ("Cobalt") | 1.2 (2026-05), not verified | Google Drive link that is dead; current builds seem to come from its Discord | no: needs a mirror |
| Project M 3.6, Legacy TE / XP, PMEX REMIX | final versions | no official host, or MEGA / Drive | no: needs a mirror |

- **"REX Raturdays" looks like an event, not a build**: what a search of the web finds is the weekly REX tournament (Saturdays, start.gg brackets). If it plays its own build, it is one more catalog entry; if it plays REX's release, it is REX. The mockups list it as its own game only because the card did. Question 6 below.

## 2. The idea in three sentences

1. **A built-in game is a catalog entry**, not a file the player hunts for: the launcher knows its name, its picture, its exact files (by hash) and where to get them, downloads them at the first Play or Join, and keeps them current. Project+ and Brawl are the first two entries; they are built in today.
2. **Play on a game is a room the player did not have to pick.** The search joins the room another search opened for that game, or opens one and waits in the game, as Unranked waits in Online Training. The room is listed with the others, so a player browsing the list can end someone's search too. There is one pool of players, not a queue pool and a room pool.
3. **The page takes the Play page's shape**: the game and its Play on top, the public rooms under it. The long list of games becomes a menu.

Point 2 is why the queue does not "conflict with Other Games": it is Other Games. It is also Sarah's "queue-made room", and it needs no new netcode: a search is `mods-create` or `mods-join` with a flag.

## 3. The page: three concepts

All three keep the head (title, info icon, Controller), keep Brawlback's rooms, replace "Your games" with something smaller, show each game's picture (a mod's logo, a disc's box art), and give a room's row its game's picture so the list can be read at a glance. A room of a built-in game the player does not have is no longer greyed out as "No game": Join downloads it first (the download arrow, as Brawlback's rooms have it).

### A. The picker (recommended)

`A-1-picker.png`, `A-2-menu-open.png`, `A-3-not-downloaded.png`, `A-4-downloading.png`, `A-5-searching.png`, `A-6-project-plus.png`, `A-7-brawl.png`, `A-8-narrow-window.png`

One raised panel, as Play's: the game's picture, the game as a dropdown, **Create room** and **Play**. Under Play, what the search would meet: "1 in queue · 6 in game" (the 2v2 row's words), or the download's size for a game not on this computer. The public rooms and Brawlback's rooms are under it, side by side.

The dropdown opens a menu as wide as the panel with two columns: **Built in** on the left, **Your games** on the right with Add mod folder and Add game under them. A row is the picture, the name, the release, and on the right either the players in it now or what it would download.

- For: it is the dropdown the card asks for; the page has the same shape as Play (learn one, know both); it has the most room for the rooms; it survives the narrowest window unchanged; a game's edit pencil, bin and Codes are in one place for the picked game instead of on every row.
- Against: the other games are one click away, not on screen: a player does not see that Cobalt X exists until they open the menu (the room list's pictures and Home's row of pictures make up for some of it).

### B. The shelf

`B-1-shelf.png`, `B-2-your-games.png`, `B-3-downloading.png`, `B-4-narrow-window.png`

The games are pictures in a row with two tabs (Built in, Your games). The picked game's line is under the row with Create room and Play; then the rooms as in A.

- For: the best looking of the three; every built-in game is on screen with its players or its size.
- Against: it costs about 140 px more height than A, so the rooms start halfway down; seven built-in games fill the row at this window size, and an eighth needs a scroll or smaller cards; the player's own games are behind a tab.

### C. A page per game

`C-1-game-page.png`, `C-2-all-rooms.png`, `C-3-project-plus-with-brawlback.png`, `C-4-downloading.png`, `C-5-searching.png`, `C-6-narrow-window.png`

The games are a list on the left (All, Built in, Your games); the right side is the picked game's own page: Play, Create room, and only that game's rooms. Brawlback's rooms of the game are in the same list under Brawlback's mark (Project+ and Brawl), so the separate Brawlback box is only on "All".

- For: scales to any number of games; a game feels like a place (its rooms, its players); Brawlback's rooms sit where they belong.
- Against: two levels to learn (the list, then the page); the game's page is narrow, so names wrap and the list scrolls; "All" has no Play; it is the furthest from the card's "dropdown".

**Recommendation: A.** It answers the card most directly, it is the least cramped, and it is the smallest change in what a player must learn. If the catalog grows past what a menu shows well (about a dozen built-in games), the menu's left column can scroll, or C's list can replace the menu later without changing anything else.

## 4. Home: where "Play Anything" goes

`overview-home.png`, `home-1-fourth-button.png`, `home-2-in-the-panel.png`, `home-3-top-right.png`

1. **A fourth button under Play 2v2** (recommended): the built-in games' pictures and "26 in game" where the other rows have their ETA. It reads as a fourth way to play. The panel grows by one row (41 px).
2. **In the panel's empty middle**, between the buttons and the rank: the button over the pictures. The panel keeps its height; it is busier, and at a narrow window it is the first thing that has to give way.
3. **Top right, beside Launch Project+**: the quietest; it says nothing about what is behind it.

The button opens Other Games with the game last played there picked. A click on one of the pictures opens it with that game picked.

## 5. What Play does

| The picked game | Play | Runs in |
|---|---|---|
| Project+ ("Great for Emissary") | Unranked, exactly as Home's Play unranked: our matchmaking, our in-game menus, Brawlback's queue too when its button is on. Under Play: the ETA and Brawlback's button | EmissaryRecomp or Dolphin, the player's Settings choice |
| Any other built-in game (Brawl, REX, Cobalt X, Brawl Minus, ...) | A search for that game (below) | Dolphin (whole-machine rollback, as every Other Games room) |
| One of the player's own games without an SD card (Mario Kart Wii, Melee, ...) | The same search, keyed by its disc | Dolphin |
| One of the player's own games with an SD card that is no catalog entry | No Play, only Create room: a search would have a stranger's card downloaded | Dolphin |

**A search**, step by step:

1. The launcher looks for a newer release of the game (as before a Brawlback search: never search on an old version) and downloads what is missing, with the bar and Cancel in the panel. Play needs no second click.
2. mm is asked for the game's oldest search room with an open slot and a ping under Unranked's limit. There is one: Dolphin starts and joins it (the running game is sent over: 30 to 50 MB, seconds on a good line, up to half a minute on a slow one). There is none: Dolphin starts the game and opens a room marked as a search (public, two slots).
3. While the player waits they are in the game, alone, and can play. The launcher shows the room in the room panel as today, "Searching · 0:42" under Cancel, and the sidebar's box with the game's name. The room is in everyone's list with the stopwatch in place of the person icon; a click on it joins it like any room.
4. The opponent arrives as a second controller plugged in. Both stay as long as they like; rematches need nothing. Leaving and pressing Play again is "next opponent".

Rules that keep it fair and safe, each a default to confirm:

- A search room runs **the catalog's codes only** (for Brawl: the recommended netplay set, "the best codes"), never the host's own codes.
- **The card is never a stranger's.** A built-in game's SD card is pinned by its hash in the catalog, so both players have the same bytes before they meet, and the "SD cards can be used to run code on your Wii" question never comes up in a search.
- **Unrated, unrecorded**, as every Other Games room (brawl-mods.md decision 13).
- "It could boot to the css automatically": a catalog entry can carry boot codes (Project+'s BootToCSS, the same for Brawl). The searcher then waits on the character select screen, which is where the opponent lands. Not needed for a first version.

Later, if wanted: a search over several games at once (tick the games, the first room found wins), which is what "Play Anything" would mean taken literally.

## 6. The catalog

One list, served by our server, read by the launcher at start, every 6 hours and before a search. An entry:

```jsonc
{
  "id": "rex",
  "name": "REX",
  "release": "Release 0½ Hotfix 1",        // as its makers name it
  "tagline": null,                          // Sarah's words, e.g. "Great for Emissary"
  "art": "/downloads/games/rex.png",
  "disc": "RSBE01",                         // the Brawl disc from Settings; checked as today
  "launcher": { "path": "Launcher/REX Netplay Launcher.elf", "sha256": "405d96..." },
  "sdCard": { "root": "2b3ca7...", "bytes": 6200000000 },   // its listing is on the server by this root
  "codes": [],                              // the codes its search rooms run
  "searchSlots": 2,
  "play": "room",                           // "unranked" for Project+
  "sources": [ { "kind": "mirror", "base": "https://.../games/chunks/" } ]
}
```

- **`launcher.sha256` and `sdCard.root` are the hashes rooms already compare** (`ModBuildParts`: the launcher's SHA-256 and DolphinTool's card root). A built-in game is a `ModBuild` whose parts equal an entry's; so a player who already has REX in "Your games" has the built-in REX without a download, and a room hosted from a hand-added copy of the same release is the same game.
- **Downloads are by chunk hash**, with what the room card sync already has: a card's listing (a hash per 64 KiB chunk and its files, `DolphinTool sdhash --listing`), which the accounts server keeps per card root since rooms compare cards before a join (`sd_listing.ts`, `sd_cards.rs`). The launcher fetches the entry's listing, compares it with the card it has (`DolphinTool sdcompare`: the old release, or Project+'s card for a build made from it) and fetches only the chunks that differ. A hotfix that changes 50 MB downloads 50 MB. Because every chunk is checked against the listing, and the listing against the catalog's root, the bytes can come from anywhere: our mirror, the mod's own plain `sd.raw` where it publishes one (Range requests, as Brawlback's set-up reads Project+'s), or the room's host for a mod we may not mirror.
- **What exists already and becomes one thing**: the built-in Project+ and Brawl (`ModsManager.refreshBuiltIn`), Project Punch's download, update and card making, Brawlback's zip-by-Range reader and block-diff card (`remote_zip.ts`, `card_build.ts`), the room card sync's file listing (`sd_listing.ts`), the recommended codes (`recommended_codes.json`, which would move into the catalog so codes change without a launcher release), the known-mod names (`known_builds.ts`).

### 6.1 One installer for every game

Sarah, 2026-12-02: "we should have some reusable abstraction for how each game is downloaded and extracted, as they could all be in different formats." Today the launcher has four installers that each know one thing: Project+'s release, Project Punch (a GitHub zip whose files are written into a card), Brawlback (a zip read by Range, a card built from blocks) and EmissaryRecomp (zip or tar.gz). A catalog entry instead carries a **recipe**, and one engine runs it. Every step is an interface with a few implementations; a new format is one new implementation, not a new installer.

```jsonc
"install": {
  "from": [                                  // tried in order; the first that answers
    { "kind": "http", "url": "https://.../REX_0.5.1_Dolphin.rar", "bytes": 6100000000, "sha256": "..." },
    { "kind": "github-release", "repo": "MinuseryGames/Minusery-Dolphin", "tag": "v5.1.5-1", "asset": "*-Windows.zip" }
  ],
  "unpack": "auto",                          // by the file's first bytes: zip, rar, 7z, tar.gz, or none (a bare sd.raw)
  "take": {                                  // where the two files are inside; absent: found as "Add mod folder" finds them
    "launcher": "**/Launcher/*Netplay*.elf",
    "sdCard": "**/Wii/sd.raw"                // or "sdFiles": "**/sd/**": loose files written into a new card
  }
}
```

| Step | Interface | Implementations |
|---|---|---|
| Fetch | `GameSource`: its size, whether it answers Range, a stream from an offset (so a download resumes) | `http` (any direct link), `github-release` (the asset's link from the API); later a mirror of chunks (section 6) |
| Unpack | `GameArchive`: its entries, one entry as a stream | zip (by Range when the source answers them, so only the wanted entries are downloaded: `remote_zip.ts`), tar.gz, bare file; rar and 7z through a bundled 7-Zip program (or a WebAssembly unrar; picked when a link needs one): download whole, extract the wanted entries, delete the archive |
| Find | `take`'s patterns, else `folder_import.ts`, which finds a mod folder's launcher and card for "Add mod folder" today | one |
| Card | the image as it is, or loose files written into a card (Project Punch's card maker writes a zip's files into a copy of Project+'s card) | two |
| Check | the launcher's SHA-256 and the card's root against the entry (section 6) | one: a file that fails is deleted, and the next `from` is tried |

One job type for all of it (phase, bytes done, bytes in all, Cancel), so the panel's bar, the sidebar and a room's Join show any game's download the same way; free disk space is checked before the first byte (a rar needs its own size and the card's until it is unpacked). A game lives in `<game files>/games/<id>/<release>/`; the bin deletes that folder; an update writes the new release beside the old one and removes the old when it is whole. A shared Google Drive file turned out to be a link a program can follow, Range requests and all (section 0.1), so `google-drive` is a `from` kind beside `http` and `github-release`; a Drive folder, MediaFire and MEGA are not.

### 6.2 Updates without a launcher release: one downloader, one publish tool (round 4)

Sarah, 2026-12-02: "our generic abstraction for like, game downloads should support updates. i should be able to push updates without a launcher push / version bump. not sure if it needs generic downloaders for every type of distribution or whatever." It does not. Section 6.1 put a reader for every host and archive format into every player's launcher; this replaces it. The formats are a problem once per release, on the machine that publishes, not on every player's.

**The launcher knows one thing: our store.** For each release of a game the store holds the launcher file, the card as a pack (each 64 KiB chunk compressed on its own, one after another, with an index of where each is; unused chunks left out), and the card's listing (its chunk hashes). The launcher:

1. reads the catalog (the server's list: at start, every 6 hours, before a search or a join);
2. for a game to install or update, fetches the release's listing and compares it with the card it has (nothing, the old release, or Project+'s card for a build made from it);
3. fetches the chunks that differ by Range requests against the pack and writes them into its card; checks the card's root against the catalog's.

So an install and an update are the same code, an update costs what changed, and a download can stop and go on. Nothing here depends on the launcher's version: a new game or a new release is a new row in the catalog and new files in the store. The catalog carries a format number; a launcher that meets a newer one than it knows skips those entries, which is the only time a launcher update is needed.

**The publish tool knows the many things**, on Sarah's PC (or the board's): `games publish <id> --release "1.1.1" --from <link, archive or folder>`.

1. Gets the build: a folder, a direct link, a GitHub release, a shared Google Drive file (section 0.1: it downloads by program).
2. Unpacks it with 7-Zip, whatever it is (zip with Deflate64, rar, 7z, tar.gz).
3. Finds the launcher file and the card (as "Add mod folder" does); a build that ships loose card files gets a card made.
4. Checks that the build boots to the character select screen in the harness and stays in sync against itself; patches the card's boot code if it has to.
5. Hashes, packs, uploads what the store lacks, and writes the catalog row as a draft.
6. The board shows the draft with Publish. Players have it at their launcher's next look.

For the builds on GitHub (Project+, Project M 3.6 Reload, Brawl Minus, Project+ All-Stars) a daily look at their releases can run steps 1 to 5 by itself.

**Where the store is** (question 3). The files are large (a card is 2 to 7 GB, about half packed) and must answer Range requests:

- **Releases of a GitHub repository of ours**: free, fast everywhere, Range works, nothing to run. An asset is at most 2 GB, so a pack is cut into parts. It is where the launcher and EmissaryRecomp already come from.
- **A storage bucket without egress fees** (Cloudflare R2 or the like): no size limit, cents a month for 50 GB, needs an account and keys.
- The server's own `/data`: no new account, but its bandwidth and disk are the site's.

Section 6.1's recipe lives on, moved: `from`, `unpack` and `take` are the publish tool's arguments, not catalog fields a launcher reads.

**Pushing a mod's update** (round 1's sketch; section 6.2 is the current one):

1. `pp-admin game publish rex --release "Release 0½ Hotfix 2" --from <the mod's Dolphin folder or archive>` hashes the launcher and the card, cuts the chunks, uploads the ones the mirror lacks, and writes a draft entry.
2. The harness plays the draft against itself for four minutes on two Dolphins (its sync test, as run by hand for the Other Games titles of card 1094); a desync stops the draft.
3. The board shows the draft with Publish, as patch notes. Published, every launcher has it within its next look; a player on the old release updates at their next Play.
4. For the mods on GitHub (Project+, Brawl Minus, Project+ Ex's parts) a daily look at their releases can run steps 1 and 2 by itself and leave only the click.

**Where the bytes live** (round 1's question 5; answered in round 2: the teams agree, and Sarah will send the links): REX, Cobalt X and the older mods are on Drive, MediaFire, MEGA or Discord, which a launcher cannot download from. Mirroring them means asking their teams (REX counts its downloads on its own page) and somewhere to keep about 15 GB to start: the server's `/data` behind Cloudflare, or a bucket without egress fees. Without a mirror those mods still work the way they do today (the player adds the folder once; the launcher recognises it as the catalog's), they just are not one click.

## 7. Work, in build order

1. **Launcher only**: the page (the picked concept) over today's data, with the two built-in games and the player's own; pictures (box art by game ID, a logo per catalog entry); Home's button. No server change.
2. **The catalog**: the server's list and `pp-admin game`, the launcher's download and update of an entry (Brawl Minus first: it is on GitHub), Join on a room of a built-in game the player lacks.
3. **The search**: mm marks a room as a search and answers "the room to join, or open one"; counts per game in `GET /v1/rooms`; the sidebar box; Discord's activity line.
4. **The mirror and the publish pipeline**, once question 5 is answered; then REX, Cobalt X and the rest.

Dolphin needs nothing new for 1 to 3 beyond passing the search flag through `--mods-room`.

## 8. New words, for Sarah's review

Every label in the mockups is one the launcher has, except:

- "Play Anything" (the card's).
- "Great for Emissary" (the card's "great for emissary").
- "Built in" as the menu's heading (the launcher has the badge "BUILT IN").
- The games' names and releases (data, from their makers).

Reused as they are: "Play", "Create room", "Public rooms", "Room code", "Join", "Your games", "Add game", "Add mod folder", "N in queue · N in game", "Searching · 0:42", "Cancel", "Downloading", "Update (212 MB)", "No game", "All".

## 9. Questions

1. Which page: **A** (picker, recommended), B (shelf) or C (a page per game)?
2. Where on Home: **1** (fourth button, recommended), 2 (in the panel) or 3 (top right)?
3. Project+'s Play on this page is Unranked, with EmissaryRecomp and Brawlback as on Home. Right, or should Project+ here be a whole-machine room like the others? Answered 2026-12-02: a whole-machine room (section 0).
4. A search room is two players. Should the casual builds (REX) search for up to four?
5. May we mirror the mods that are on Drive, MEGA or Discord (it means asking REX's and Cobalt X's teams), and where: the server's `/data` or a bucket?
6. Is "REX Raturdays" its own build, or REX's release played on Saturdays?
7. The first built-in list. Proposed: Project+, Brawl, Brawl Minus (all three can be fetched today), then REX, Cobalt X and Project+ Ex once they can be.

## 10. The mockup kit

`launcher/.scratch-pa/` in the `play-anything` worktree (`D:\code\pm_rollback\.claude\worktrees\play-anything`; a copy in `run/design/play-anything/kit`): a scratch Storybook config with one story that draws a whole window (`?v=a1`, `b1`, `c1`, `h1`, ...; `&w=1150` for the narrowest page beside an open rail). From `launcher/` with a short PATH: `npx storybook dev -c .scratch-pa -p 6141 --ci --no-open`, then `bash .scratch-pa/shoot.sh a1 "A-8-narrow-window=a1&w=1150"` writes the PNGs. `round5.tsx` is round 5's screens (`?v=v1` .. `v3`, `x1`, `x2`; `&w=980` is the narrowest page), `round4b.tsx` is round 4's screens (`u1` .. `u7`), `round4.tsx` its first try with bigger cards (`t1` .. `t6`), `round3.tsx` is round 3's screens (`?v=p1` .. `p7`, `p1s`, `n1h`, `n1p`, `n2h`, `n3h`, `n3p`, `names`), `round2.tsx` round 2's (`r1` .. `r8`, `hs`, `hst`, `hs1`, `hsr`), `concept_a.tsx`, `concept_b.tsx`, `concept_c.tsx` and `home.tsx` round 1's; `catalog.ts` is their data. It needs `PartChip` and `RoomPanel` exported from `mods_view.tsx` (this branch's only source change). The games' pictures (`static/art`) are the mods' own logos and GameTDB's box art, fetched for the mockups and not in git.
