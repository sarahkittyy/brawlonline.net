# Skins online: every machine of a match shows a catalog skin

Board card 2202, branch `skins-sync` (2026-12-20). The other half of the card is branch
`skins-library`: the player's skin library, the packaging tool, the Skins page and the admins'
Requests view (`docs/design/skins-library.md` §10). Background: `research/09-skins.md` §5.2, §10-12
(local, not in git) and `docs/design/skins.md` (the preview).

Two kinds of skin:

- **Catalog skins**, curated by admins on our server: the only skins other players ever see. A
  catalog skin stands in for one stock CSS slot of its fighter (its *base slot*). When a player locks
  in with one, every machine of the match that has its file shows it for their port. A machine
  without the file plays the base slot. Nothing waits for a skin.
- **Client-side skins**, from the player's own library (GameBanana, Brawl Mart, a file): shown only
  on that player's own machine, in their own port. Every other machine plays the base slot.

## 1. Decisions

| Question | Decision |
|---|---|
| What is shared | Catalog skins only. An admin approves a request (one button in the Requests view: the launcher packs the link, the server checks it again) or publishes a bundle with the tool. Admins remove and restore entries. No per-account uploads and no limit per account. |
| When is it decided | The session's host decides it **with the game's setup** (`MaybeDecideSetup`), per port: the port plays its lock-in's skin only when every other machine said it has the file. A machine that has not answered is waited for at most 250 ms (`SKIN_ANSWER_WAIT`), then counts as no. The setup is what every machine plays, so all load the skin or all load the base slot. |
| A missed skin | That game plays the base slot everywhere. The machine that lacked it fetches it while the session runs (§3, `skinsWanted`), and the next game has it. |
| The owner's own view | The owner's machine shows their catalog skin in their own port even when another machine lacked it (that machine plays the base slot; the skeleton is the stock one, so the game is the same). |
| Getting the files | **Idle prefetch**: while no game runs, the launcher fetches the catalog's skins, the ones players have on most first (§11), then newest first, a few every 2 s, until the cache is 90% full. While Play's game is open and no match runs (menus, a set's character select, Ranked's strikes) it fetches what this match's players locked in, then the card's skins it lacks, one every 2 s. Nothing is fetched during a match. |
| Pictures | A port that plays a skin shows its battle portrait and stock icons on every machine that shows the skin (§10). |
| Cache | `<userData>/skins/catalog-cache`, **250 MB** by default (Settings > Skins, 50-2000 MB), oldest last use out. Nothing is deleted while Play's game runs (its card reads the files). Clear empties it (not while the game is open). |
| Setting | Settings > Skins: **Show Skins** (`showOthersSkins`, on by default). Off: catalog files are not put on the card and this machine answers no for every skin, so other players play their base slots here. It does not change what this player shows: their skin still plays where every machine has it, and on their own machine. |
| Fallback | Always the skin's base slot, which is what the lock-in's costume byte already carries (never costume 0). |
| Bones | A catalog skin must have exactly the stock skeleton of its base slot's costume on that build: the server's `skin_check` and every receiver's check against its own card and disc (`pack::CardAndDisc`; P+ leaves some stock costumes to the disc). Hitboxes hang off bones, so a machine without the file plays the same game. The packaging tool aligns near-identical skeletons first (`skins-library.md` §10.3). |
| Client-side skins online | Shown only on the owner's machine, and only when the library marks the skin safe online (`checks.verdict == "safe"`: the stock skeleton). Otherwise it plays its base slot online on the owner's machine too. |
| Backup | Only the catalog's entries and their sources (`pp-backup.sh` leaves out `skin_files`' rows). The files can be fetched again from their sources and packed again. |

## 2. The timeline

When is the opponent's skin known, and how long until the game's setup? Measured in players' logs
(`run/bug-reports`, December 2026: 395 Unranked, 405 Ranked, 50 Direct and 1,002 room games),
match found (`[Matchmaking] Match ID`) to `game 1 setup`:

| Mode | Match found to game 1 setup | Why |
|---|---|---|
| Unranked | 0.70-0.92 s (11 matches) | The stage is random. The host sets up as soon as both lock-ins are in (about 0.7 s, once connected). |
| Ranked | 12.4-95 s (7 matches, median about 22 s) | Game 1 strikes stages first. |
| Direct | about 0.7 s | As Unranked. |
| Rooms | 0.6-0.9 s from the match id | The players sit on the room's CSS before; the match id is made when all have locked in. |
| Every game after the first | the whole previous game, then the CSS | |

- Every mode locks in before its match starts: Unranked and Ranked on the waiting room's CSS
  before the search, Direct and rooms on their CSS. So the opponent's skin is in the first lock-in
  heard, about 0.7 s before the setup (Ranked: before the strikes).
- **Ranked**: a skin not here at the lock-in is fetched during the strikes. The game puts it in
  `skinsWanted`, the launcher fetches it outside a match, and `ready` names it; every state message
  carries this machine's answers again, so the host's setup after the strikes gives the skin
  (`test_ranked_skin_fetched_during_the_strikes`). A median costume is 467,709 bytes, the largest
  1,096,170, so a few seconds of the 12-95 s are enough on most lines.
- **Unranked, Direct, rooms**: no time to fetch for game 1, so game 1 shows a skin only when the file
  is already here. Waiting for it would hold the match, which the card rules out. "Already here" is
  made the usual case by the prefetch: the skins players have on most first (§11), the whole
  catalog while it fits the cache, and Play's card listing the most used first when the card can't
  take them all.
- A skin that is not here in time plays the base slot with the base pictures on every machine for
  that game; nobody waits (`test_catalog_skin_on_both_machines[only-its-owner]`: no machine sits
  out `SKIN_ANSWER_WAIT`).
- **mm sending each player's enabled catalog skins at match found** (evaluated, not built): it would
  name the skins about 0.7 s before the lock-in names the picked one, which is no time to fetch
  either; what helps is knowing them minutes before, which §11 gives every launcher for every
  player at once.

## 3. The flow

```
 admin's launcher               accounts                        player's launcher            game (core + plugin)
 Approve: pack, upload files ─> PUT /v1/admin/skins/files/<sha>
          publish manifest ───> POST /v1/admin/skins/catalog
                                GET /v1/skins/catalog ────────> catalog.json (every 30 min idle)
                                GET /v1/skins/files/<sha> ────> catalog-cache (idle prefetch, checked)
                                                                Play: every catalog skin on the card
                                                                (overlay v2 virtual files), skins.json ─> own map, ready list
 lock-in {costume = base slot, sk = catalog id} ── peer ──> "ska": has it / not (per skin)
 host's setup: port's skin = id when every machine said yes (250 ms at most), else 0
 SESSION's SKINS: per-port skin + "this machine has it" ──> plugin: lends the port a tag record named
                                                             U+E000 + id; P+'s Tag Based Costumes open
                                                             Fit<Name>$E000E<hi>E<lo>.pac
 game-status.json skinsWanted (ids this machine lacked) ──────> fetched for the next games
```

- **Card.** P+'s Tag Based Costumes load `pf/fighter/<folder>/Fit<Name>$<name in hex>.pac` for a
  slot whose tag record has that name, and the plain costume when there is no such file. The
  plugin lends a skinned port a record named with a reserved marker. For catalog id N (24 bits):
  `U+E000, U+E000|(N>>12), U+E000|(N&0xFFF)`, so `FitFox$E000E000E005.pac` is Fox's file of catalog
  skin 5. For the player's own client-side skin in CSS slot S: `U+E001, U+E000|S`
  (`FitFox$E001E014.pac`). `<Name>` and `<folder>` come from the launcher's `fighters.rs`.
- **Files on the card.** At Play the launcher writes Play's card overlay (`library_setup::
  play_overlay`) with the library's extra slots, then (`sync::play_files`) the player's own skins and
  the catalog's skins under their marker names: own first, then the most used (§11), then those
  already downloaded, then the newest, within the card's free space less 8 MB (`CARD_MARGIN`, or a
  quarter of what is free on a fuller card; P+'s own card has about 47 MB free, so about 35-80
  catalog skins fit). Overlay v2 (Dolphin's `SDCardStorage`) lets such
  a file's bytes come from a host file, read when the game reads it and zeros until it exists. So a
  skin fetched while the game runs is there for the next game without restarting Dolphin. The list
  is kept in `<userData>/skins/play-skins.json`.
- **`Online/skins.json`** (launcher -> game, version 1): `show`; `own`, every extra CSS slot with a
  skin (`kind`, `slot`, `baseSlot`, `catalogId` or 0, `online`, `pictures`); `ready`, the catalog
  skins on the card whose file is here with its listed size (`catalogId`, `kind`, `baseSlot`,
  `pictures`). `pictures` is the skin's pictures file when it is here (§10). The core re-reads it
  every second.
- **Lock-in.** The plugin looks the picked CSS slot up in the SKINS map (from `own`). Found: the
  lock-in carries the base slot as its costume and the catalog id as `sk`. An extra slot never
  leaves the machine. A peer without skins support ignores `sk`.
- **Answers.** Each machine answers every peer's `sk` with `ska` (it has the file and `show` is on),
  in its state messages.
- **Setup.** The host's `DecideSkins` (above). The joiners take the setup as it comes.
- **Game.** SESSION's SKINS section gets each port's agreed skin and a bit per port for "this
  machine has the file". The plugin lends the marker only where both say so, and for the owner's
  own port also when only the owner has it.
- **Wanted.** A peer's skin this machine lacked goes into `game-status.json` `skinsWanted` (only
  with `show` on, kept 10 minutes, at most 16). The launcher's loop fetches it during the session,
  and `ready` names it for the next game.

## 4. Size, heaps, and the checks

- Sizes from what the game's memory holds (measured, skins-library.md §11.1): stored at most
  **1,228,800 bytes** (`MAX_STORED`; the file is copied whole into the Network heap, whose largest
  free block is 1,320,704 bytes in an online match), unpacked at most **that fighter's limit**
  (`skin_check::max_unpacked`: the room its port's fighter resource heap leaves beside the
  fighter's own files, less 64 KiB). The same rule on the server (publish), in the receiver's check
  and in brawl-pack; larger is refused, online and offline.
- `server/crates/skin_check` (the same source on the server and in the launcher): sizes; LZ77
  bounds; ARC and BRRES structure; only a costume's sub-file kinds; MDL0 v9 sections and bones; the
  skeleton's canonical bytes (compared with the base slot's stock costume by the receiver; its
  SHA-256 kept by the server).
- Not proven by the checks: every MDL0 field the game reads for drawing. Mitigations: only files an
  admin approved are ever loaded; an admin removes an entry for every later list (§5); the switch
  turns it all off.
- Real sizes (brawl-pack, `skins-library.md` §10.4): bundles 530-557 KB for one costume and its
  pictures. A player fetches only the costume (about 470 KB at the median), and pictures only for
  the Skins page.

## 5. Server

- `migrations/0066_skins.sql`:
  - `skin_files`: sha256, kind (costume or picture), bytes, size, unpacked size and skeleton hash
    for costumes, uploader.
  - `skin_catalog`: id (1..16,777,215, the plugin's 24 bits), build, fighter (cosmetic id), base
    slot, name, author, `source` (jsonb, where the skin came from), path, costume sha256 and size,
    picture sha256s (csp, stc, bp, thumb), the tool's check report, `status` ok or removed (when,
    why), the request it answered, who added it. One entry per build and costume.
  - `skin_requests` (url, fighter, how many asked, status open, approved or rejected) and
    `skin_request_votes` (one per account).
  - pp_mm has no grants on them: mm does not take part.
- accounts (`crates/accounts/src/skins.rs`):

  | Call | Who | What |
  |---|---|---|
  | `PUT /v1/admin/skins/files/{sha256}?kind=costume\|picture` | admin | Raw body. Must hash to the key; a costume must pass `skin_check`, a picture be a PNG of at most 512x512 and 256 KB. 201 stored, 200 already there. |
  | `POST /v1/admin/skins/catalog` `{manifest, requestId?}` | admin | The bundle's `bundle.json` as it is. Every file it names must be stored with that kind and size (else 409 `missing_file`). 409 `already_in_catalog` for a costume already listed. Answers the entry; the request named is approved. |
  | `DELETE /v1/admin/skins/catalog/{id}?reason=`, `POST .../{id}/restore` | admin | Removed entries leave the list; their files stay. |
  | `GET /v1/skins/catalog?build=&fighter=&page=` | signed in | 200 entries a page, newest first: `{items: [{id, build, fighter, baseSlot, name, author, source, costume: {sha256, size}, pictures, addedAt}], more}`. Admins may ask `all=1` for removed entries too. |
  | `GET /v1/skins/files/{sha256}` | signed in | The file, immutable. 410 when its only entries are removed. |
  | `POST /v1/skins/requests` `{url, fighter?}` | signed in | One per account per link; a repeat counts the ask. |
  | `GET /v1/admin/skins/requests?status=`, `POST .../{id}/reject` | admin | |

  Rate limits per account: files 1,500 an hour and 6,000 a day (a first prefetch of a big catalog
  may take two days at that), the list 300 an hour, requests 20 a day.
- `pp-admin skins list [--all] | remove <id> [--reason] | restore <id> | export <out.json>
  [--files <dir>] | import <in.json> [--files <dir>] [--dry-run]`:
  - **export** writes every entry (removed ones too) with its source, manifest fields and check
    report (`EXPORT_VERSION` 1), and with `--files` the files by sha256. That is the source backup
    and the staging -> prod move.
  - **import** puts each entry on the target with its id when the id is free, skips costumes
    already listed, and names the files the target lacks (from `--files` when given). `--dry-run`
    says what it would do. Tested locally only (`admin/tests/skins_catalog.rs`); never run on prod.
- nginx: the admin upload location takes 2 MB bodies (the repo's sarahvps2 file; installing it is a
  deploy step).
- Backup: `pp-backup.sh` dumps `skin_catalog` and the requests, not `skin_files`' rows.

## 6. Launcher

`crates/skins/src/sync/`:

- `catalog.rs`: the entries, `<userData>/skins/catalog.json` (every page read, kept when the server
  is unreachable), a library skin's catalog id.
- `cache.rs`: the download cache (size from Settings, held while the game runs, Clear).
- `check.rs`, `prefetch.rs`: a fetched costume is checked (size, SHA-256, `skin_check`, the card's
  and disc's stock skeleton of its base slot) before it goes in; the idle prefetch.
- `play_files.rs`: the marker names and what goes on Play's card.
- `online_files.rs`: `skins.json`, `skinsWanted`.
- `pictures.rs`: a skin's pictures file (§10), made when a catalog skin is fetched (before its
  costume goes in the cache) and for the library's skins at Play's start.
- `in_use.rs`: what this launcher says it has on and what players have on (§11).
- `service.rs`: the loop (every 2 s). While Play's game is open: `skins.json`; outside a match the
  wanted skins, then one of the card's skins this machine lacks a tick, and §11. While idle: §11,
  the list every 30 min and 4 files a tick.
- `client.rs`: the Skins page's `CatalogClient` on the sync: the list (thumbnails as data: URLs,
  pictures kept in `<userData>/skins/catalog-pictures`), an entry's files, requests, and an admin's
  publish of a bundle (its files uploaded, each checked against `bundle.json`, then the manifest).
- `app/src/skins_catalog.rs`: the accounts calls with the session's token.
- Settings > Skins (`pages/settings/skins_settings`): Show Skins, Skin Cache (slider and what it
  holds now), Clear.

## 7. Replays and spectators

- The setup's JSON carries `sk` per port, so a replay and a spectator stream know each port's
  agreed skin. Playback gives the game the same SKINS section: the port shows the skin where that
  machine has the file, else its base slot. The game is the same either way (same skeleton).
- Not verified: seeking in such a replay on a machine without the file, and whether the playback
  Dolphin's card has the catalog files (it does when it reads Play's card with its overlay).

## 8. Game switching

The launcher's skins are Project+'s: the card's files, the fighters' CSS slots, the catalog's
entries (P+ only today). A game switched to in place (a search of several games paired in another
one, `docs/design/game-switch.md`) runs another build in the same Dolphin, with the same
`skins.json`. So the core applies `skins.json` only while the running game is Project+ (GameBuild's
key names the folder `Project+`, or is not known yet): in any other game the SKINS map is empty,
nothing is had and nothing is wanted, and a lock-in there never carries a skin.
`test_skins_stay_in_project_plus_across_a_game_switch` checks it.

## 9. Not built

- The CSS portrait of another player's skin (§10), and the stage select's cards, the results screen
  and the pause's pictures of a skinned port.
- Companions (Kirby's hats, Sheik with Zelda, Nana): only the one Fit file is used; the companions
  stay stock.
- Builds other than P+: the marker path works for every build with Tag Based Costumes (Cobalt, REX,
  Raturdays); vBrawl has none. The catalog has a `build` per entry; only P+ is listed today.
- EmissaryRecomp: reads the card through its own file layer; the overlay v2 virtual files are
  Dolphin's.

## 10. Pictures in the match

A port that plays a skin shows the skin's **battle portrait** and **stock icons** on every machine
that shows the skin (and on the owner's own machine for a skin only they show).

- **The file.** One small BRRES per skin (`sync::pictures`): textures by role, `bp` 96x112, `stc`
  32x32, `csp` 128x160, each 8-bit indexed with an RGB5A3 palette as P+'s own are; 34,464 bytes with
  all three, at most 64 KB. Made from the catalog bundle's `bp.png`, `stc.png`, `csp.png` (fetched
  with the costume, before it goes in the cache, so a costume said to be here has its pictures
  beside it) or the library's pictures, into `<userData>/skins/pictures/<costume sha256>.brres`.
  `skins.json` names it (`pictures`). Not on the card: it needs no card room.
- **Into the game.** At the match's setup the plugin writes each port's skin into SKINS `picsWant`
  (the catalog id, or `0x80000000 |` the own slot for a skin only this player has: the same skin
  as the port's tag record). Dolphin (`GameBridge SyncSkinPictures`) copies that skin's file into
  the port's 64 KB buffer at `0x937C0000 + port * 64 KB` and sets `picsHave`. The buffers are in
  the MEM2 past the plugin's pool that IOS keeps for itself on a Wii and Dolphin's never uses
  (`PPOnlineLoader pluginHeap`), so no game heap is touched, no file is read through the game (P+'s
  file patch reads a whole file into a heap block it may not get: "Alloc Buffer failed"), and
  nothing of it is in a match's saved state. The plugin publishes `picsBase` only when that memory
  is free (MEM2 end, arena end, its own pool below it).
- **On screen.** Brawl's HUD sets both pictures through MuObject `0x800B7224(obj, material, name,
  ResFile*)` (measured with a breakpoint): the portrait `InfFace.<n>` from the port's portrait file,
  P+'s stock icons (`0x80570D38`) `InfStc.<n>` from StockFaceTex. The plugin hooks it: the
  portrait's ResFile is part of the port's IfPlayer part (`+0x294`; the port at `+0x24`, the five
  stock icon objects at `+0x8C..+0x9C`, the portrait's at `+0xB8`), so the port is known, and a
  port with pictures gets `bp` and its icons `stc` from the skin's file. Base pictures otherwise,
  and for a role the file lacks.
- **Only drawing.** A machine without the file shows the stock pictures; the game is the same.
- **Not yet**: the CSS portrait of another player's skin. On the room CSS and a set's CSS the other
  players' panels show their pick before the lock-in, which carries the skin only at lock-in; the
  room's view would need each player's skin while they pick. The CSS sets its portrait through the
  same function (`setCharPic`), and the file carries `csp`, so it is the same path once the panel
  knows the skin. The owner's own CSS shows their extra slot's portrait already
  (`skins-library.md`).

## 11. Skins in use

Which catalog skins players have on, so every launcher gets those first.

- `migrations/0069_skin_use.sql`: `skin_use (uid, build, catalog_id, seen_at)`.
- `PUT /v1/me/skins {build, ids}` (signed in, at most 64 ids, ids not in the catalog left out):
  the catalog skins this account's launcher has turned on, in place of what it said before.
- `GET /v1/skins/in-use?build=` (signed in): `{items: [{id, players}]}`, the accounts that said
  so in the last 24 hours, most first, at most 300. Counts only. Both under the list's rate limit
  (300 an hour per account).
- The launcher says it when its library's catalog skins change and every 10 minutes while it runs
  (idle, or with Play's game open outside a match), and reads the counts into
  `<userData>/skins/in-use.json`. The prefetch takes the most used first, then newest first; Play's
  card lists them first too (§3), and with the game open the card's skins not here yet are fetched
  in that order.
- `cargo test -p e2e --test skins launchers_say_which_skins_they_have_on_and_read_the_counts`.

## 12. Tests

- Server: `cargo test -p e2e --test skins` (files, publish, list, remove, restore, requests,
  limits), `cargo test -p admin --test skins_catalog` (export and import into a second database),
  `cargo test -p accounts skins` (manifest checks).
- Launcher: `cargo test -p ppo-skins --lib sync` and `card_overlay` (overlay v2's host files, cache
  hold and clear, catalog pages, prefetch order and fill, the card's file plan, `skins.json`, the
  loop, a bundle's parts, pictures files, skins in use, a server that is down); `ppo-settings`
  goldens for `skinsCacheMb`.
- Game: `harness/tests/test_skins_online.py` (slow): two machines in an Unranked match; A locks in a
  catalog skin. With B having the file both machines open `FitFox$E000E000E005.pac` for A's port and
  show its pictures (a test pattern from the launcher's example `skin_pictures`); without (B's
  launcher could not fetch it: the server down or slow), B plays the base slot with the base
  pictures, nobody waits for an answer, and A still shows it. Checksums agree.
  `test_ranked_skin_fetched_during_the_strikes`: B lacks it at the lock-in, gets it during game 1's
  strikes, and game 1 shows it on both machines. A third test plays a P+
  player with a skin who is paired in Cobalt (needs `PPHARNESS_SG_COBALT` and `_BOOT`, as
  `test_search_games.py`): Cobalt's CSS has no skins and the match plays.

## 13. Open questions for the card

- **The card's own writes.** Play's card overlay keeps the game's writes to the card in memory for
  that boot only (already so for the library's extra slots, `skins-library.md` §3). With catalog
  skins on the card whenever Show Skins is on, that becomes every Play: P+'s photos, stage builder
  stages and its own replays (off online) written in a Play session are lost when it ends. The
  other way is to write the catalog files into the card itself at Play's start, as the plugin is
  (then a skin fetched during a session shows from the next Play, not the next game). Which?
- The card's room: virtual files still take card clusters, so P+'s card holds about 35-80 catalog
  skins whatever the cache holds. A larger card for Play (the launcher's template), or an overlay
  that presents more free clusters than the card has, would lift that.
- The catalog's list and files need a signed-in player (rate limits per account). Fine?
