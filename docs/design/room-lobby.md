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
| 5 | Saves | **A lobby's game starts with no save** on every starter: no Wii save of the game, no Mii data, an empty GameCube memory card; nothing is written back to the player's own save store. Each player's own save would make their machines differ, and the host's save cannot be sent without trusting it (a save can carry an exploit: Brawl's Smash Stack is one). Brawl's recommended codes unlock everything; other games start fresh. **A game whose save is ours to give starts from it** (bug report #461, TREV#867: "Still forced to toggle items off every time I boot up a room"; with no save Brawl's own rules turn items on in every room): a catalog game's makers' save (their rules, items off; `catalog.json` `save`, from our store), and the built-in P+'s from P+'s release (`<User>/NetplaySave`, what P+'s own online games start from). Each starter copies it from its own launcher's files, never the host's. The room lists the save's **key** (`build.save`: SHA-256 of each file's name, size and bytes, in name order); a member starts with the host only with the same key, else it joins after the start. A room without a key starts with no save. Vanilla Brawl and a player's own games start with none. |
| 6 | Clock | The session's fixed clock (2026-01-01), as every room. |
| 7 | Warning | **Joining asks first when it would load the host's game**: the room has started, or it is a lobby this player cannot start (decision 3), or the room cannot be looked up. Not when the player just said Yes to the host's SD card (that question warns about the same). Not for a lobby they start. |
| 8 | Late starters | A starter who leaves the room before its game connected: the others start without it. |
| 9 | Search moves | Play's search moves a lone search into another search's lobby only when it can start there (it asks nothing). |

Not built (ask Sarah): going back to the lobby after a game (now: the room's game runs until its players leave); "don't ask again for this host" in the warning; a started/lobby mark in the public rooms list.

## 3. Protocol (mm, `common::mods`)

- `mods-create`: `"lobby": true`; `build.codeKeys`: one 64-hex key per `build.codes` name, or none; `build.save`: the start save's 64-hex key, or none (decision 5).
- `mods-join`: `"starter": true` (kept only while the room has not started).
- `mods-start` (host): refused once started (`STARTED`) and with no starter (`NO_STARTERS`); the start's slots are the starters'.
- `mods-state`: `lobby`, `started` (absent from an older mm: true), `start: {slots}` once a lobby started; a player's `starter` while the room has not started.
- The public list (`PublicModRoom`): `started` (absent: true), `build.codeKeys`, `build.save`.

## 4. Dolphin

- `ModsRoom::DefersBoot` (Qt `MainWindow`, `DolphinNoGUI`): a lobby's host, and any joiner, hold the boot (no window) and start the online connection themselves (`Rooms::Start`; a boot starts it otherwise). The session is not armed before boot then.
- On each `mods-state`, `ArmNowLocked`: nothing while the room has not started; a starter in `start.slots` arms with the start's other players as peers (`Peer.code`, so `SetRoom` takes them as the same players), `join = false`, `fresh_saves`, and its own codes; anyone else arms as a joiner of a running game. Then the frontend boots (`TakeBootRequest`).
- `Machine::StartsBlank` (`fresh_saves`): `WiiRoot` leaves the game's save and the Mii data out and writes nothing back; the memory card is an empty `Session` folder, not written back. With a start save (`start_save` in the room argument, host and starter; `Machine::BlankStartSave`) the title's `data` folder gets that folder's files, in name order (at most 32 MB); one that can't be read leaves the save out (logged).
- `SetRoom`: a starter gone from the room before its hello is taken out of the players while the session connects.
- Requests: `{"op": "start"}` (launcher's `mods-request.json`, harness `mods_request`). `mods-room.json`: `room.lobby`, `room.started`, a player's `starter`.

## 5. Launcher

- `ModsManager.host`: `lobby: true`, `codeKeys`, `build.save` + `start_save` (`startSave`, `start_save.ts`: the catalog game's `save/data`, or `<User>/NetplaySave/title/00010000/52534245/data` for the built-in P+). `join`: `lobbyStart` decides (decision 3); else the `warning` outcome unless `trustHost` (the player's Yes) or `sdSync`. `moveSearch` only into a lobby it starts; `startSearchLobby` asks the search lobby's start once it has two players.
- Room panel: the host's **Start** in a lobby; the others read "Waiting for the host to start the game."; nobody shows "joining" before the start.
- `JoinWarningDialog`: the game line of the SD card question, the room's codes, the warning, No / Yes.
- New strings (Sarah's review): "Start", "Waiting for the host to start the game.", "Join <host>'s room?" ("Join this room?" without a name), "(!) Joining loads the host's game and codes on your Wii. Only join a friend you trust, never a stranger." (built on her SD card warning).

## 6. Checked

- `server/crates/common/src/mods.rs`: `lobbies_starters_and_code_keys_are_parsed`; `a_lobby_save_key_is_kept_only_when_well_formed`; `mm/src/mod_rooms.rs`: `a_lobby_starts_with_its_starters` (start, refusals, a host who took over, restart), the save key in the public list.
- `launcher`: `code_keys.test.ts`; `mods_manager.test.ts`: hosts a lobby with keys; starts a lobby on codes from its own lists, else asks first (and a started room asks); a search lobby starts with two players; search moves; a catalog game's lobby starts from its save with members of the same save, asks one with another (`start_save.test.ts`: the key).
- `harness/tests/test_mods_room.py`: `test_a_lobby_boots_its_players_together` (P+, two DolphinNoGUI: nobody boots before Start; both boot together with no save, no join or image, 0 desyncs); `test_a_lobby_starts_from_the_games_own_save` (both from the template's Brawl save, 0 desyncs); `test_a_lobby_member_who_cannot_start_joins_after_the_start`.
- Not tested: the Qt frontend's held boot (compiled only), a GameCube game's empty card, a lobby with codes in Dolphin (the launcher test covers the lines it passes), three or four starters.
