# Older releases of catalog mods: cards as files, kept releases, shared ladders

Board card "Replays of older mod releases: keep old catalog releases + shared ladders" (from the card 1294 review,
`games-review.md` section 6), 2026-12-07. After the first proposal: releases differ by the SD card's files rather
than by blocks in their order, and a Cloudflare bucket is available.

## 1. Why: card.index shares nothing between releases

`card.index` (`play-anything.md` 6.2) cuts a card into 64 KiB chunks from its first byte. A mod's next release is
a card made again, and its files start elsewhere, so no chunk lines up:

| Raturdays 1.1.1 -> 1.2.0 BETA | new bytes |
|---|---|
| card.index chunks (64 KiB from byte 0) | 0 of 76,788 chunks shared: the whole 3.99 GB pack |
| cluster-aligned blocks | 69% shared (but most mods' cards have 2 KiB clusters: too small to list) |
| **whole files** | 9,377 of 10,461 files the same; 1.38 GB packed (mostly new music) |
| 64 KiB pieces inside files | 60 MB less than whole files: not worth it |

So every update so far downloaded the whole card, and the store had no way to keep a release cheaply.

## 2. card.files (built)

`tools/games/games.py` writes, per release, `card.files` beside `card.index`. The launcher reads it in
`launcher/src-tauri/crates/dolphin_games/src/card_files.rs`.

- **Pieces:** each file of the card in 1 MiB pieces from the file's own first byte, wherever the file sits
  (fragmented files are several runs). Whatever no file holds (FAT, folders, free space, the slack after a file's
  last byte) is cut along the card's 64 KiB boundaries. A piece is named by its hash (SHA-256, first 16 bytes) and
  lists every place on the card it goes. The places cover the card exactly once (the launcher checks), so a card made
  from it is byte for byte the release's (its root, `DolphinTool sdhash`, is the same).
- **Packs:** a release's folder packs only the pieces no earlier release of the game has (`files.pack.NNN`, a piece
  never split between two). The catalog's `card.packs` lists every pack the release's pieces are in, its own and
  older releases'.
- **Making a card:** into `sd.raw.next` beside the card the player has (which stays whole until the new one is),
  then renamed over it. Pieces already right in `sd.raw.next` are kept (a download that stopped), pieces the cards
  here have are copied (the release before, the player's own copy, kept releases; read by walking their FAT, so
  moved files are found), the rest fetched: from our packs, or from a makers' plain card file (`source` kind `card`)
  by the piece's runs. Zip sources and launchers from before card.files still use card.index.
- **Measured (2026-12-07, test store E:\brawl-online-testing\mod-releases):** 1.1.1 publishes 3.49 GB of pieces;
  1.2.0 BETA adds 1.36 GB. A first install from card.files is 4.24 GB (card.index: 3.99 GB).

## 3. Every release is kept (built)

- **Catalog:** publishing a new release moves the one it replaces into the game's `releases` (newest first), with
  its card.files (made then from its pack if it had none), and deletes that release's card.index pack (only
  launchers from before card.files read it, and they only get the newest). `games.py files --id <game>` gives the
  newest release a card.files without publishing again; `check` rebuilds every release from its pieces.
- **Launcher:** `Games.installRelease(id, release)` gets an older release into
  `<games>/<id>/releases/<release>/` (launcher file + `sd.raw`), its pieces copied from the game's own card where they
  are the same. `releases()` lists them; a replay of that build plays on it (`DolphinManager._findPlusFamilyCard`).
- **Replays:** mm's games table keeps the older release's entry with `"retired": true` and `"catalogRelease"`
  (the catalog's release name). A replay of it without the files offers "Download and play" (card 1298's dialog),
  which now gets that release instead of the newest.
- **mm:** a retired entry plays nothing: `hello`/tickets with its key are an unknown build's, `modes` none. It may
  share its codes with the release after it (a release that changed only card files).

## 4. Shared ladders (built)

A new release is a new id in mm's table. With `"ladder": "<older id>"` its Ranked sets rate the older release's
ratings: mm reads a player's rating by the ladder, writes it into `mm_matches.ladder` (migration 0059), and accounts
rates `ratings.game` / `rating_events.game` by it. The launcher asks for the leaderboard and profile with the
ladder's id. Without `ladder`, the release is its own ladder, as before.

## 5. A new release of a catalog mod, step by step

1. `games.py publish --store <store> --id <game> --release <new> ...` (the old release goes to `releases`).
2. In `server/config/games.json`: the old entry gets `"retired": true` and `"catalogRelease": "<old>"`; the new entry
   (new id, its codes) gets `"ladder": "<old id>"` (or the old entry's own `ladder`).
3. Upload the store's new files (the new release's folder; the old release's card.files and packs stay where they are).

## 6. Not done

- **The card root in a replay's INFO** (proposal step 4). A replay names its build by boot file + codesets only. Two
  releases with the same codes (a release that changed only card files) are one key: such a replay maps to the
  first matching entry of games.json, the newest. Recording `cardRoot` needs a core change (Config + ReplayRecorder)
  and the launcher passing the catalog's root.
- **Hosting:** the R2 bucket (`brawlonline`, cdn.brawlonline.net) mirrors prod's disk through pp-cdn-sync, which
  deletes objects that left prod. Old releases' packs kept only in R2 need a prefix pp-cdn-sync leaves alone;
  nothing is published yet.
- **Size shown before an older release's download:** the replay dialog's "Download and play" has no size (the
  catalog has `card.download`; a string is not added without review).

## 7. Cobalt 1.35 (2026-12-08): a release that waits for the next launcher

A new Cobalt card (board card 1388; a Google Drive file named `SD.raw`, 8 GiB, card root `78dc5d5f...`). Nothing on
the card names its version: "1.35" is ours, after 1.34.

**What changed** (file diff of the two cards, `tools/sdcard/fat32.py`): 25 files added, 12 removed, 47 changed.
`NETPLAY.GCT` changed (eight pointer offsets moved by 0x20), so the build's keys are new: netplay
`ddf5a650825fa98d7a81d83351f091aa` (P+'s Netplay Launcher), offline `76f206408cd31b2404112978161fe302` (the catalog's
"Cobalt Launcher.dol", P+'s Offline Launcher). The netplay stage select (`pf/stage/switch/SwitchFF.rss`) is the same:
same 61 stages, so mm's lists stay; two name images changed: 0x29 is "Entrance" (was Mementos; new icon, same stage
files) and 0x52 is "Velvet Room" (`stageslot/52.asl` names Velvet where it named Venom; `STGVENOM*.pac` are gone).
Fighters (Sora, Lyn, Isaac, Shadow, Marth's costume and more), music and menu archives changed besides.

**In the repo:** games.json `cobalt-1.35` (the new keys, `"ladder": "cobalt-1.34"`, everything else 1.34's) before
`cobalt-1.34`, now `"retired": true, "catalogRelease": "1.34"`; the launcher's stage table and Cobalt's War word
for the new id (`game_stages.ts`, `game_special.ts`). Ruleset files keep their game's id: one made for
`cobalt-1.34` is that release's, not 1.35's (none were ever published: mod rulesets ship with the same release).

**Store:** `games.py publish --id cobalt-x --release 1.35` on the staging store. From 1.34 the update is 72 MB of new
pieces (card.files); a first install 7.17 GB. 1.34 is kept in `releases` with its card.files (7.17 GB of pieces).

**On the site, ahead of the launcher.** The site's catalog is read by released launchers at every start, and the
release that plays 1.35 online is the next one (mm learns its keys with the same push). So 1.35 goes into the site's
catalog before the push, in a form released launchers cannot read:

- the new entry comes FIRST, as our launcher file, `card.index`, card.files and its packs, with no `card.parts` and no
  makers' download. 0.2.34 (`origin/main` 68627b363) drops an entry with a launcher file and no parts
  (`(launcherUrl !== null) !== parts.length > 0`); vBrawl's entry on the site relies on the same rule.
- 1.34's entry stays after it, unchanged. Both launchers keep the first entry of an id they can read, so 0.2.34 keeps
  1.34 (and its Other Games rooms), and the next release takes 1.35, updating from the player's 1.34 by its pieces.
- Checked by running both parsers on the composed catalog (0.2.34's `catalog.ts` from `origin/main` and today's).

Nothing is left to do after the push. Later (optional, once 0.2.34 is gone): drop the second `cobalt-x` entry and
1.34's `card.index` pack (7.27 GB) from the server. Until the Mac build is out, Mac players on 0.2.34 stay on 1.34.

The server's part: 1.34's card.files and packs are made on the server from its `card.index` pack (`games.py files`;
zlib 1.3.1 here and there, so byte-identical; checked by SHA-256 before use), so only 1.35's own files go up
(about 76 MB). Script: `run/scratch/cobalt-next/prod_publish.py` (`check` is read-only; `files`, `catalog`, `all`).

**On the site since 2026-12-09 04:13 UTC** (before the push): 1.35 first, 1.34 after it; the catalog before it is
`/var/backups/pp-games/catalog-20261209T041322Z.json`. 1.34's card.files made on the server matched ours byte for byte.

## 8. A release with the same keys: newest release before Play, and `ahead` (2026-12-09)

Cobalt's refresh card (board card, 2026-12-09) changed fighters (Goemon, Waluigi, Shadow, Ridley, Mythra, Greninja,
Bomberman, Lyn's size) but not `NETPLAY.GCT`, `NETBOOST.GCT`, `RSBE01.gct`, `BOOST.GCT` or the boot file, so its game
keys are 1.35's. mm pairs by key, so it would pair an old card with a new one, and that match desyncs. The launcher has
to keep them apart itself.

**Newest release before Play** (`dolphin_mods/src/online_release.rs`). The launcher's online Play of a mod (`mods_playOnlineGame`,
`mods_hasOnlineGame`) takes only a card on the catalog game's newest release: a catalog download whose release is the
catalog's, or a player's own copy whose card root is not one of the catalog's older releases'. None there:
`hasOnlineGame` is false, so Play downloads the update and then plays (use_play.ts), and so does a switch to the game
(online_game_sync.tsx). The launcher's multi-game search never takes a game that needs a download. This holds only while
the catalog is read: offline, or with the store down, whatever is here plays, as before. A games.json entry with a set
`catalogRelease` (a retired release, kept for its replays) is not held to the newest.

Only a match started after the update is safe. A Dolphin already open on the old card when the release goes out still
queues on it until closed; desync recovery handles those few matches.

**`ahead`: a release staged for the next launcher.** The catalog's top-level `ahead` is a list of `{ level, games }`
blocks. A launcher reads the blocks of its `CATALOG_AHEAD_LEVEL` and below (highest first) before `games`, and keeps
the first entry of each id it can read. Launchers released before it (origin/main up to 0.2.36) read only `games`.
A release in `ahead` level 1 is therefore the game for the launcher that reads level 1 and nothing for older ones. It
is not the section 7 trick (an entry shape old parsers drop), so any entry shape works. The next release with the same
problem uses level 2 once a launcher reads it.

**Cobalt's refresh card** goes on the site in `ahead` level 1 as release "1.35.1". It keeps 1.35 in `releases`, and
1.35 stays in `games` for released launchers. Its update from 1.35 is its card.files pieces. After the launcher push
every launcher reads `ahead` (released ones must update before they play). Later, optionally, its entry can move into
`games`.

**On the site since 2026-12-10 01:05 UTC** (before the launcher push): `ahead` level 1 holds Cobalt X 1.35.1 (card
root `8df6def8...`, 22.7 MB of new pieces from 1.35); `games` is unchanged. The catalog before it is
`/var/backups/pp-games/catalog-20261210T010516Z.json`. Checked on the public URL with 0.2.34's parser, origin/main's
and this launcher's: the first two read exactly what they read before. The script was
`run/scratch/cobalt-refresh/prod_ahead.py` (`check|files|catalog|all`). An `ahead` entry keeps its game's place in
the Other Games list (the order of `games`).

## 9. R+ (2026-12-10): REX Raturdays TE renamed, a release for the next launcher

REX Raturdays TE is called R+ from this release on (board card, 2026-12-10; a card named `R+ -0½.raw`, 5.64 GB,
the same `rex_` folder and the same launcher file as 1.2.0 BETA, `REX Rauncher (Brawl Online).elf`). "-0½" is the
card's file name; nothing on the card says more.

**What changed** (file diff with 1.2.0 BETA): 16 files added, 7 removed, 2,933 changed (2,837 of them CSS portraits
in `pf/info/portrite`). `BOOST.GCT` and `NETBOOST.GCT` changed (KJoeFireball moved into `ft_kjoe.rel`; the CSS
coins and icon hit test moved into a new plugin, `pf/plugins/CSSCoins.rel`: the icons float, tilt and roll, the hit
areas are diamonds), so the keys are new: netplay `23a1af0d61ecd591701d437d4bbf65af`, offline
`6494c2af95c1fd236b26da1d45682a10`. Fighters (Pac-Man's costumes, Sora, Roxas and more), the CSS, stage select, title
and menu archives, songs, and a new stage: R+'s own Online Training (`stageslot/27.asl`, `stageinfo/Online_Training.param`,
`melee/STGONLINETRAINING.pac`). `SwitchFF.rss` and the stage table did not change, so the stage lists stay.

**In the repo:** games.json `rplus` ("R+", "R+ Online", the new keys, `"ladder": "rex-raturdays-1.2.0"`, the rest
1.2.0's) before `rex-raturdays-1.2.0`, now `"retired": true, "catalogRelease": "1.2.0 BETA"`; the launcher's stage,
fighter and Special tables for the id; the catalog game keeps its id `rex-raturdays-te` and is shown as R+
(`catalog_game_name`, `plain_build_name`). The waiting room plays the card's own Online Training (`room_stage.rs`,
pplus-mods.md), and the plugin no longer adds a second Sandbag to a stage that makes its own (game-code.md).

**On the site:** the release goes in `ahead` level 2 (`CATALOG_AHEAD_LEVEL` is 2 from this launcher), as Cobalt's
1.35.1 went in level 1: released launchers keep 1.2.0 BETA, the next one takes R+, and mm learns the keys with the
same push. Until a player's launcher updates, their 1.2.0 BETA is a retired build to mm.

## 10. Cobalt 1.35.2 (2026-12-17): new keys from one byte, a release for the next launcher

A new Cobalt card (board card, 2026-12-17; `sd.raw`, 8 GiB, card root `83a02b03...`). Nothing on it names a version:
"1.35.2" is ours, after 1.35.1.

**What changed** (file diff with 1.35.1): 11 files added, 47 removed, 32 changed. `BOOST.GCT` changed by one byte:
the hold-L table (`Source/ProjectM/CSS.asm`, Shield Rewrite Data) now gives CSS slot `0x67` its own fighter, Zero,
where it gave `0x80`. That is the offline boot's character select only (`NETPLAY.GCT` is unchanged), but `BOOST.GCT`
is part of both game keys, so both are new: netplay `ebd84436bb4cfa166beb80d998d6f602`, offline
`87845816f72b1a5c3dd1c9f816c3bcff`. Besides: fighters (Sora's new specials, Isaac, Kazuya, K. Rool, Sceptile and
seventeen more), `ft_krystal.rel`, four tracklists and songs. `pf/fighter/fierce/` and `pf/fighter/rogue/` are gone.
Fierce (`0x5C`) keeps its FighterConfig and is still the hold-L form of CSS slots `0x3F` and `0x7D`, so it joins
Cobalt's banned characters (pplus-mods.md). The stage select files, the Code Menu files the netplay fix reads
(`dnet.cmnu`, `data.cmnu`, `MECH_HUB/idx.dat`) and `stageslot` are unchanged, so the stage tables and fixes are 1.35's.

**In the repo:** games.json `cobalt-1.35.2` (the new keys, `"ladder": "cobalt-1.34"`, `0x5C` added to
`bannedCharacters`, the rest 1.35's) before `cobalt-1.35`, now `"retired": true, "catalogRelease": "1.35.1"` (1.35
and 1.35.1 share keys; a replay of either maps to 1.35.1, section 6). The launcher's stage, fighter and Special
tables and the netplay stage select fix take the id (since section 11: `"tables": "cobalt-1.35"`).
`CATALOG_AHEAD_LEVEL` goes to 3.

**Store:** `games.py publish --id cobalt-x --release 1.35.2` on the staging store: 0.11 GB of new pieces from 1.35.1;
a first install 7.17 GB. 1.35.1 is kept in `releases` (its card.index pack deleted there).

**On the site:** the release goes in `ahead` level 3, as R+ went in level 2: launchers reading level 1 or 2 keep
1.35.1, older ones 1.35, the next one takes 1.35.2, and mm learns the keys with the same push. Only the new release's
own folder goes up (launcher, `card.index`, `card.files`, `files.pack.000`, about 107 MB); the older releases' files
are on the server. Script: `run/scratch/cobalt-1215/prod/prod_cobalt.py` (`check` is read-only; `files`, `catalog`,
`all`). It checks the composed catalog with this checkout's parser (a level 3 launcher) and that nothing outside the
level 3 block changes.

## 11. The launcher reads mm's games table from the server (2026-12-17)

Until now every release of a mod needed a launcher release: the launcher built `server/config/games.json` in (the
menu, keys, ladders, retired releases) and keyed its own tables by mm's id (stage select pages and lists, the mods'
fighters past P+'s kinds, Special words, the netplay stage select fix). A launcher that did not know the new id
could neither recognise the new card nor show its stages.

**The table comes from the server.** mm serves the table it plays at `GET /games` on its status listener; accounts
gives it to anyone as `GET /v1/games` (cached for 60 s; when mm does not answer, the last copy, else 503). The
launcher (`ppo_accounts::games_table`) starts on the copy it kept in its profile (`games-table.json`), else the one
it was built with, asks at start and every 10 minutes, and puts a new table in place for its Rust side
(`ppo_common::games_catalog::install`: online_games, game_stages, game_special, netplay_stages, plus_family) and the
page (`gamesTable_get` at start, waiting at most 4 s; the `games_table` event after). A table it can't play from
(not JSON, Project+ not first, a ruleset it can't read, a bad `tables`) is dropped and the one in place stays. Each
table put in place is kept for the rest of the run, so what was read from an older one stays valid.

**mm's table is published, not deployed.** `pp-admin games publish <games.json>` checks the file as mm reads it and
stores it in `games_tables` (migration 0063). mm reads that every 30 s and plays the published table of the highest
`version` when it is higher than the `version` of the `config/games.json` it was built with; it swaps it in while it
runs (`Input::GamesTable`): new hellos, tickets and rooms take it, nothing under way is cut. So the file's top-level
`version` goes up with every change: a deploy of a newer file wins over an older published table, and a published
one wins over an older deployed file. `pp-admin games status` says which one mm plays; `pp-admin games withdraw
<version>` takes one back (mm plays the next newest within 30 s). With `MM_GAMES_FILE` (staging, the harness) that
file is the table and nothing published is read.

**`tables`: a release on an older release's launcher tables.** A games.json entry may name, by id, the release
whose launcher tables it plays with (`"tables": "cobalt-1.35"`). Use it when the release leaves the stage select
files, the Code Menu files the netplay fix reads, `stageslot` and the fighter list as they were (Cobalt 1.35.2,
section 10). It must name another mod's entry that has no `tables` of its own, never Project+'s; mm refuses to
start on a table that breaks this, and the launcher drops it.

**A retired release's id** (a switch saved before the table retired it) is read as the release of its catalog game
the menu has (`online_game`/`onlineGame`), so a player on Cobalt stays on Cobalt, and the new release downloads as
a switch's does (online_game_sync.tsx).

**A new release of a catalog mod, from now on** (launchers from the first one at `ahead` level 3 on; mm from the
deploy that has migration 0063 on):

1. `games.py publish` of the card, as in section 5, and its files to the server.
2. `server/config/games.json`: raise `version`; the new entry with its keys, `ladder` and `"tables": "<the release
   whose tables it keeps>"`; the old entry `retired` with its `catalogRelease`. Commit it (the next push deploys the
   same file).
3. `ssh ... sudo pp-admin games publish -` with that file on stdin: mm plays it within 30 s, launchers read it
   within 10 minutes. No push.
4. After those 10 minutes, the site catalog: the new release replaces its game's entry in `ahead` level 3 (or in
   `games` once no launcher older than level 3 plays). Catalog last, so no launcher downloads a card mm does not
   know.

**Cobalt's next release** goes on its normal codes (`pplus-mods.md` section 4): its entry gets `"offlineBoot": true` and
in `codes` only the Offline Launcher's key (`game_key.py` with `Project+ Offline Launcher.dol`), and 1.35.2 is retired
with both of its keys. Publish it only once the launcher that knows `offlineBoot` is out, and mm with it: an older
launcher does not find the release's card in the table and cannot play Cobalt online until it updates.

**What still needs a launcher:** a release whose stage select, Code Menu stage files or fighter list changed (its
tables are new: add them under its id), a new mod, and anything outside the table (a new rule, menu or file of the
card the launcher patches). Older launchers (level 2 and below) keep their built-in table: a release for them still
goes through `ahead` as before.

## 12. R+ 2027-01-01

R+'s makers now publish the card's files on GitHub (github.com/S-A-U-Z/Rex-Raturday, commit `73cfba349`). Nothing there
names a version, so "2027-01-01" is ours. Their launcher file is the one we already have.

**The card** is not published, only its files. Ours is -0½'s card made larger (5.25 to 6 GiB: the new files do not fit),
with every file not in the repository deleted and every other one written, then each file's git hash checked against the
repository's tree. `HD Textures` is left out: Dolphin loads those from its own folder, not from the card. One file is not
the makers': `pf/plugins/CSSRebrand.rel`, below.

**What changed:** Goemon (`0x96`) and a second Dark Pit (`0x98`, L on Dark Pit) are new, both Byleths are gone. New L-loads:
Young Link, Suitless Samus, Toon Zelda, one on slot `0x10` (`0x8F`). Landings without an L-cancel keep sliding (`L-Cancel.asm`, `carryMomentum`). Each
name has an input buffer (`InputBuffer.asm`); online every match player's name index is `0x78`, so everyone has none.
Ratura has two alternates, on L and R. `CSSCoins.rel` is now `CSSRebrand.rel`. All four codesets changed: the netplay key is
`e16902d16c59f357950d007318f90ffc`. REX's offline launcher file was not at hand, so the entry has that one key only.

**The table:** games.json version 9, `rplus-2027.01.01` with `"ladder": "rex-raturdays-1.2.0"` and `"tables": "rplus"`
(the stage table and `SwitchFF.rss` are -0½'s, and no new fighter is a P+ character's form), and `rplus`, now retired with
`catalogRelease` "-0½".

**The hook that clashed, moved on the card.** `CSSRebrand.rel` has a hook of its own at `0x8001792C` (the frame loop), where
our match HUD's is. The hook library moves its relative branch into our stub as it is, so with our plugin of 0.2.84 and
before the makers' card dies on its first frame ("Unhandled Exception 3", SRR0 `0x82084050`), on any launcher file. Our
card's copy of the plugin sets that hook two instructions later, at `0x80017934` (`lbz r0, 0xed(r30)`): the same place in
the frame, after the same call, with nothing in a register it could lose. Six words of the file, by their offset in it:

| offset | makers' | ours | what |
|---|---|---|---|
| `0x1D4` | `387E0118` | `881E00ED` | the stub's displaced instruction |
| `0xECC` | `63FF792C` | `63FF7934` | the address |
| `0xED8` | `6D49387E` | `6D49881E` | the instruction it expects there, high half |
| `0xEDC` | `2C090118` | `2C0900ED` | low half |
| `0xEF0` | `61297930` | `61297938` | the way back |
| `0xF20` | `392986D4` | `392986CC` | the branch to the stub |

So the release needs no launcher release and goes out as section 11 has it (`ahead` level 3). Our loader also keeps a mod's
hook at an address of ours from the next launcher on (`loader.cpp` `keepModsHook`: ours runs, then the mod's); the card
plays with both plugins. **Do the same to `CSSRebrand.rel` in R+'s next release** while a launcher up to 0.2.84 plays:
it is not in the game's key, so nothing else would tell. `CATALOG_AHEAD_LEVEL` is 4 from the launcher with `keepModsHook`
on, for a release that needs it.

Of our other 58 hooks in the main program none is taken by the card (each compared with the disc in the running game
without our plugin). **For the next mod release: boot the card with our plugin before anything else**, a mod's new plugin
can take any address of ours.

**Tag costumes** did not load on R+ in any online match, -0½ included: a plugin fix, so that part comes with the next
launcher, with no change to the card (game-code.md, "R+ reads the name from the character select's record").
