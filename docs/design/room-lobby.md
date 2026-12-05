# Other Games lobbies: start together, inputs only

_2026-12-04. Built. Sarah's board, after Brawlback's host-Gecko-code "RCE" (Brawlback v1.0.2 fixed theirs): "we could implement it now where rooms are created as lobbies only, matchmaking starts you in the queue in a room that doesn't start. you can start it whenever, even with one player. if you join a room that hasn't started, you don't get the warning. you only get the warning on a started room", then "go for it. implement"._

## 1. Why

Joining a running Other Games room loads the host's whole machine: its RAM, its saves, its codes (`docs/brawl-mods-security.md`). Whatever the host's game holds runs on the joiner's emulated Wii. That stays the way into a game that has started. A lobby adds the other way: everyone boots the game on their own machine at the same moment, from their own disc, card and codes, and only controller inputs go between them, as in a P+ match (or Slippi). Nothing of the host's runs on a player who started with the others.

## 2. Decisions

| # | Topic | Decision |
|---|---|---|
| 1 | Which rooms | **Every room the launcher opens is a lobby** (`"lobby": true`). An older launcher's room is not: its game runs from its creation, as before. |
| 2 | Start | **The host presses Start**, whenever, alone too. Play's search room starts by itself once a second player is in it. |
| 3 | Who starts | **Starters**: the host, and every member whose join said it can boot the game as the room does: the same build (disc, launcher, card or none: `build.hash`) and SD card root, and every one of the room's codes found in its own launcher's lists. Anyone else waits in the lobby too and joins the running game right after the start (the host's machine, as any joiner). |
| 4 | Codes | The host's room lists each code's **key** beside its name (`codeKey`: SHA-256 of the kind and lines). A member looks each key up in its own lists (the game's codes, Your Dolphin, Recommended, Dolphin's list, then the code database) and boots on those lines, under the room's names (the names are part of the session's codes, the same on every machine). One key missing: not a starter. |
| 5 | Saves | **A Brawl game's lobby starts from the host's save, without collect.vff, on every starter**, and asks nothing (bug report #461, TREV#867: "Still forced to toggle items off every time I boot up a room": with no save, Brawl's own rules turned items on and there were no name tags; Sarah's board, 2026-12-04: "let's just go back to sending the host's save on room start, with no warning", "no collect.vff" for every Brawl mod). collect.vff (Stage Builder stages, replays, snapshots) never goes: a crafted custom stage runs code (Smash Stack); every machine adds P+'s empty one instead (`NetplaySave`, SHA-256 49fa2374..., the same in every P+ release), and a machine without it is no starter. The host's save is its store's (a catalog game's makers' save starts it once), else the catalog's, else for the built-in P+ P+'s own. The host's launcher packs it and puts it on the accounts server under its SHA-256 (`build.save`); each starter's launcher fetches it before Dolphin starts, one that can't is no starter. At the end the host's game's save goes back to the host's store (its own collect.vff kept), as a room's did before lobbies; a starter's store is never written. Other games' lobbies start with no save, no Mii data and an empty memory card, **except a host who starts alone**: no other machine boots with it, so its game plays the build's own saves (Wii save, Mii data, memory card) and keeps what it writes, as a room's host did before lobbies; anyone who joins after the start loads the host's machine, as any started game (bug report #485, TAY#4, launcher 0.2.32, Kamen Rider: "save files in other games are being ignored"). |
| 6 | Clock | The session's fixed clock (2026-01-01), as every room. |
| 7 | Warning | **Joining asks first when it would load the host's game**: the room has started, or it is a lobby this player cannot start (decision 3), or the room cannot be looked up. Not when the player just said Yes to the host's SD card (that question warns about the same). Not for a lobby they start. |
| 8 | Late starters | A starter who leaves the room before its game connected: the others start without it. |
| 9 | Search moves | Play's search moves a lone search into another search's lobby only when it can start there (it asks nothing). |

Not built (ask Sarah): going back to the lobby after a game (now: the room's game runs until its players leave); "don't ask again for this host" in the warning; a started/lobby mark in the public rooms list.

## 3. Protocol (mm, `common::mods`)

- `mods-create`: `"lobby": true`; `build.codeKeys`: one 64-hex key per `build.codes` name, or none; `build.save`: the SHA-256 of the host's packed save (accounts `PUT/GET /v1/room-saves/{key}`, `room_saves.rs`, migration 0053; nginx location `^/v1/room-saves/[0-9a-f]{64}$`, 5m), or none (decision 5).
- `mods-join`: `"starter": true` (kept only while the room has not started).
- `mods-start` (host): refused once started (`STARTED`) and with no starter (`NO_STARTERS`); the start's slots are the starters'.
- `mods-state`: `lobby`, `started` (absent from an older mm: true), `start: {slots}` once a lobby started; a player's `starter` while the room has not started.
- The public list (`PublicModRoom`): `started` (absent: true), `build.codeKeys`, `build.save`.

## 4. Dolphin

- `ModsRoom::DefersBoot` (Qt `MainWindow`, `DolphinNoGUI`): a lobby's host, and any joiner, hold the boot (no window) and start the online connection themselves (`Rooms::Start`; a boot starts it otherwise). The session is not armed before boot then.
- On each `mods-state`, `ArmNowLocked`: nothing while the room has not started; a starter in `start.slots` arms with the start's other players as peers (`Peer.code`, so `SetRoom` takes them as the same players), `join = false`, `fresh_saves`, and its own codes; anyone else arms as a joiner of a running game. Then the frontend boots (`TakeBootRequest`).
- `Machine::StartsBlank` (`fresh_saves`; not for a host alone in `start.slots` with no `start_save`, #485): `WiiRoot` leaves the game's save and the Mii data out and writes nothing back; the memory card is an empty `Session` folder, not written back. With a start save (`start_save` in the room argument, host and starter; `Machine::BlankStartSave`) the title's `data` folder gets that folder's files, in name order (at most 32 MB); one that can't be read leaves the save out (logged). The host's (`keep_save`, `Machine::KeepsStartSave`) goes back to its store file by file at the end, the store's collect.vff left as it was.
- `SetRoom`: a starter gone from the room before its hello is taken out of the players while the session connects.
- Requests: `{"op": "start"}` (launcher's `mods-request.json`, harness `mods_request`). `mods-room.json`: `room.lobby`, `room.started`, a player's `starter`.

## 5. Launcher

- `ModsManager.host`: `lobby: true`, `codeKeys`, `build.save` + `start_save` (`hostSave`, `room_save.ts`: pack without collect.vff, upload, unpack into `<User>/Online/room-saves/<key>` with P+'s empty collect.vff). `join`: `lobbyStart` decides (decision 3; with `build.save` it fetches and unpacks the save too, else no starter); else the `warning` outcome unless `trustHost` (the player's Yes) or `sdSync`. `moveSearch` only into a lobby it starts; `startSearchLobby` asks the search lobby's start once it has two players.
- Room panel: the host's **Start** in a lobby; the others read "Waiting for the host to start the game."; nobody shows "joining" before the start.
- `JoinWarningDialog`: the game line of the SD card question, the room's codes, the warning, No / Yes.
- New strings (Sarah's review): "Start", "Waiting for the host to start the game.", "Join <host>'s room?" ("Join this room?" without a name), "(!) Joining loads the host's game and codes on your Wii. Only join a friend you trust, never a stranger." (built on her SD card warning).

## 6. Checked

- `server/crates/common/src/mods.rs`: `lobbies_starters_and_code_keys_are_parsed`; `a_lobby_save_key_is_kept_only_when_well_formed`; `accounts/src/room_saves.rs` (pack header checks), `e2e/tests/room_saves.rs`; `mm/src/mod_rooms.rs`: `a_lobby_starts_with_its_starters` (start, refusals, a host who took over, restart), the save key in the public list.
- `launcher`: `code_keys.test.ts`; `mods_manager.test.ts`: hosts a lobby with keys; starts a lobby on codes from its own lists, else asks first (and a started room asks); a search lobby starts with two players; search moves; a lobby starts from the host's save (its store's, seeded from the catalog's), sent without collect.vff, the starter unpacks the same files, a save the server lacks asks (`room_save.test.ts`: pack, unpack, empty collect.vff).
- `harness/tests/test_mods_room.py`: `test_a_lobby_boots_its_players_together` (P+, two DolphinNoGUI: nobody boots before Start; both boot together with no save, no join or image, 0 desyncs); `test_a_lobby_starts_from_the_hosts_save` (both from the template's Brawl save, 0 desyncs; the host's store gets it back with its own collect.vff, the starter's nothing); `test_a_lobby_member_who_cannot_start_joins_after_the_start` (the host started alone: its own saves); `test_a_host_alone_plays_its_own_saves` (#485: the store's save in, kept at the end).
- Not tested: the Qt frontend's held boot (compiled only), a GameCube game's empty card, a lobby with codes in Dolphin (the launcher test covers the lines it passes), three or four starters.
