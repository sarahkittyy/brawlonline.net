# Rooms: protocol, launcher endpoints and the launcher-game hand-off

_2026-10-09. What is built: the server side (`server/crates/mm/src/rooms.rs`, `server/crates/common/src/rooms.rs`, `GET /v1/rooms` in accounts), `mmclient room` / `mmclient online`, and the launcher's list on Home > Overview with its side of the hand-off. Dolphin's side is built on branch `rooms-dolphin` (`Online/Rooms.cpp`, `RoomMessages.cpp`, GameBridge; the game interface is `docs/rooms-game-interface.md`); the game's room CSS is not built yet. The decisions behind it are in `docs/design/rooms.md`._

## 1. Pieces

| Piece | Where | What it does |
|---|---|---|
| Rooms | mm, in memory (`rooms.rs`) | Codes, slots, host, Teams, public flag, readiness, the start. A room lives while someone is in it, and its code is free again when it empties. A restart of mm (every deploy) drops every game's online connection; mm saves its rooms when it is stopped (`mm_saved_rooms`, one row) and the next mm puts them back before it takes connections, each member's slot kept 60 s for their game, which joins its room again by itself (bug report #178, 2026-10-28). A member not back by then leaves as a dropped connection does; a start under way is called off (everyone readies again), a game under way goes on. A crash saves nothing: its rooms are gone. A member whose connection drops keeps their slot for 60 s the same way (bug report #1102, 2026-12-26): their game joins again by itself, the room's games start without them meanwhile, and a room whose every member dropped is not listed. Not in a 2v2 party, nor while a set is on (the set waits for them by itself). |
| Online connection | mm, ENet UDP 43113, the same port as tickets | A running, logged-in game keeps one connection open: `hello`, then `room-*` requests, and mm pushes the room's state. It is also the heartbeat for the online count. |
| Room game ticket | mm, the existing ticket path | When a room starts, each member sends an ordinary `create-ticket` in mode 3 (Teams) with the room code; every member gets one `get-ticket-resp` that lists all of them. This replaces Slippi's Teams search for code-based multi-player. Direct, Unranked and Ranked are unchanged. |
| Status | mm, HTTP on loopback (`MM_STATUS_LISTEN`, default `127.0.0.1:43181`) | `GET /status`: the online count and the public rooms, refreshed twice a second. |
| Room list | accounts, `GET /v1/rooms` | What launchers read (session auth). accounts reads mm's status (`MM_STATUS_URL`, default `http://127.0.0.1:43181/status`) and serves one read for 1 s. |
| Hand-off | `<User>/Online/join-room.json` and `game-status.json` | A room clicked in the launcher reaches the game through a file next to `user.json`; the game reports busy or idle in another. |

Rooms are never ranked and never change a rating. Each room game is recorded in `mm_matches` for the match history (mode 3, with the room's code, its mode and each player's slot and team: section 3), and every player's game reports it like a 1v1 (`POST /v1/ranked/report-game`, with every player's place; `server/README.md`).

## 2. The online connection

All messages are JSON in reliable ENet packets on channel 0, like tickets (`server/README.md`, "Matchmaking server"). The client connects with 3 channels: channel 1 carries spectating's uploads (`docs/spectate-protocol.md` §1), channel 2 the room's game to a member who watches it (§2 "Watching the room's game").

### `hello` (client → server)

```json
{"type": "hello", "user": {"uid": "…", "playKey": "…"}, "appVersion": "0.1.0", "platform": "win", "engine": "dolphin", "engineVersion": "v0.1.0", "netcode": 2, "chatKey": "3d40…", "gameAlive": true}
```

`engine`, `engineVersion` (optional, from builds after 2026-11-19): the engine that runs the game, `dolphin` (our Dolphin; `engineVersion` its git describe, `v0.2.5` for a release) or `emissary` (EmissaryRecomp running the same online core; its own release), and `unknown` from an engine that does not say. Absent: our Dolphin (every older build). mm keeps them with the connection: its speed checks and speed reports are stored with them, and its log lines name them (`docs/design/brawl-online-core.md` §10, "Which engine"). Tickets carry the same two fields.

`netcode` (optional, from builds after 2026-12-01, bug report #406): which games it can play online (the core's `BrawlOnline::NETCODE_VERSION`, Engine.h; 2 = the frame-end present). Absent: 1 (every older build). Two games of different ones fail the session's barrier ("match setup differs"), so mm keeps them apart: Unranked, Ranked and 2v2 pair only equal ones; a Direct pair of different ones ends both tickets (`<code> plays a newer version` / `older`); in a room, a game older than a playing member's is refused `room-ready` (`<name> plays a newer version`), and one that readied before the newer player sat down is made not ready with the same error when everyone else is ready, so the room never starts that game (sitting the older player out lets it start). Tickets carry the same field.

`chatKey` (optional): the install's chat identity key, 64 hex digits; chat on this connection is `docs/chat-protocol.md`.

`gameAlive` (optional, `true` from builds after 2026-10-22): the game sends `game-alive` while its emulation runs (below).

`pairRoom` (optional, `true` from builds after 2026-11-03): the game plays a 2v2 party's pair room (below, 2v2 parties; `docs/design/2v2.md`, "The pair room").

The same checks as a ticket, in the same order: the build (below), the uid and play key, the ban, a connect code. Then mm answers and keeps the connection:

```json
{"type": "hello-resp", "gameAlive": true}
```

(`gameAlive`: this mm takes `game-alive`; the game sends it only then, since an older mm answers an unknown message with a `room-error` that the game would show) or refuses and disconnects:

```json
{"type": "hello-resp", "error": "Close Dolphin and update to 0.2.1", "latestVersion": "0.2.1"}
```

- **The game.** `game` (optional) is the build of the game the game runs (`<folder>:<hash>`, `docs/design/pplus-mods.md` §2): Project+ when absent, or a mod of it that mm lists (`config/games.json`). The connection's rooms take only players of that build (`room-error {op: "room-join", error: "That room plays another game."}`), and a build mm does not list is refused: `hello-resp {error: "This version of Cobalt\ncan't play online here yet."}`. Tickets carry the same field. A public room of a mod has `game` (mm's id) and `gameName` in the room list. `hello-resp` may carry `sssLine` and `cardPlate` (0-15 each, absent when 0): where that build's stage select has room for the game code's turn line and where its cards' name plates are, which the online core passes on to the game (`docs/design/pplus-mods.md` §3). A room plays rulesets of its own build only (a ruleset's `game`, `docs/rulesets-protocol.md`): `room-create {ruleset}` and `room-ruleset {code}` with another build's answer `room-error {error: "That ruleset is for another game."}`, and the remembered ruleset is taken, kept and forgotten only by rooms of its build. A mod's games are never listed for spectators.
- **The build.** `appVersion` (CI stamps the release version into the online core; EmissaryRecomp sends the release of the core it was built from) and `platform` (`win`, `mac`, `linux`, `linux-arm64`) are checked against the newest build of that platform in the launcher's update feed (`MM_UPDATE_FEED_DIR`: `latest.yml`, `latest-mac.yml`, `latest-linux.yml`, read again every 10 s), and against `MM_MIN_APP_VERSION` if set. Each platform has its own: the macOS build goes live later (Apple's notarization), and its players keep playing on the previous one meanwhile. A build that sends no `platform` (older than the field) is held to the oldest feed among the platforms it can be from: builds are published only through the feeds, so a 0.1.41 cannot be a macOS build while the macOS feed is at 0.1.28. A game with `engine: "emissary"` is checked exactly as a Dolphin of its `appVersion` on its platform until recomp builds have their own feed (`latest-emissary.yml`, `latest-emissary-mac.yml`, `latest-emissary-linux.yml`, `latest-emissary-linux-arm64.yml`: the core release of the newest recomp build), then against that one (`server/crates/mm/src/versions.rs`). Production's mm (with `MM_UPDATE_FEED_DIR`) also reads EmissaryRecomp's latest GitHub release every minute (`MM_EMISSARY_RELEASE_URL`, `off` to stop; with the last answer's ETag, so an unchanged release is a 304 that GitHub's rate limit doesn't count): its `manifest.json`'s `brawlOnline` is the recomp feed of each platform the release has a download for (Windows, Linux, macOS) and no `latest-emissary*.yml` names, so a launcher release never makes an unchanged recomp out of date, and a recomp older than the latest recomp release is told to update to it. The Android app's games (`platform: "android"`, its recomp and its Dolphin) are held to that app's own newest release instead: mm reads KittenBrix/brawlonline.net's releases every 10 minutes (`MM_ANDROID_RELEASES_URL`, `off` to stop) and takes `brawlOnline` from the `manifest-android.json` of the `android-v*` release published last (no drafts or prereleases, and it must have an APK), so a launcher release leaves phones playing until the app has a version to update to; games of different `netcode` are still kept apart. A `latest-emissary-android.yml` put in the feed folder comes first (`version:` = the oldest release phones may play), to make phones update when a release breaks play with older ones without a new `netcode`. The PlayStation 3 port's games (`platform: "ps3"`) are held to its own releases the same way: jpolo1224/btest's (`MM_PS3_RELEASES_URL`, `off` to stop), the release published last, whatever its tag, that is no draft or prerelease and has a download and a `manifest-ps3.json` (`{"brawlOnline": "0.2.77"}`, the release of the core it was built from: the `appVersion` its games send); `latest-ps3.yml` in the feed folder comes first. One too old is told "Update to 0.2.78". Until mm's first read of an app's releases after it starts, and while it has none, that app's games are not held to the launcher's feed. Until the first answer after mm starts, a recomp is not held to the launcher's feed. Tickets (`create-ticket` also carries `platform`) are checked the same way, and so is a room's `room-ready` with `ready: true`, which a game left running across a release is refused: `room-error {op: "room-ready", error: "Close Dolphin and update to 0.2.1"}`. The game shows the text in red on the CSS; Dolphin keeps its build until it is closed, and the launcher updates then. A recomp is told in its own words, with its release's version, not the core's: "Close Emissary and update to v0.7.3" ("Close Emissary and update" before mm has read the release).

- **`emissary-update`** (2026-11-26, `docs/design/brawl-recompiled.md` §16). `{"type": "emissary-update", "version": "v0.7.2"}`, server → game, no answer: an `engine: "emissary"` game whose `engineVersion` is older than the latest recomp release (its tag, `manifest.json` `version`) on a platform that release has a download for. Sent right after its `hello-resp`, and to every such online connection as soon as mm reads a new release. A game whose `engineVersion` is no version (`""`, a development build) is never told. The game shows "Update Available" and puts the version in `game-status.json` (`emissaryUpdate`, `docs/rooms-game-interface.md`); games before it ignore the type.

- **One per account.** A second `hello` from the same account (another game) closes the older connection with `{"type": "error", "error": "Signed in from another game."}`; the older one leaves its room.
- **Heartbeat.** ENet's own keepalive: mm drops a peer it has not heard from for 10 s (`set_timeout(32, 5000, 10000)`, as for tickets). The game must keep servicing this host (also during matches; it is a separate ENet host from the P2P one). Nothing else is sent while idle.
- Online connections never hit the 10 s "no ticket" idle timeout.
- **`game-alive`** (bug report #105, 2026-10-22). `{"type": "game-alive"}`, no answer, every 2 s while the game's emulation runs, from a game whose `hello` said `gameAlive` to an mm whose `hello-resp` did. The ENet keepalive above comes from Rooms' own thread, so a game whose emulation froze (or was paused) kept its connection up: a Ranked opponent's game froze 18 s into a game and stayed connected for 19 minutes, and the other player's "opponent left" waited all that time (it blames nobody while the opponent's game is connected). The CPU thread ticks it at every emulated field, every game frame (the loop top hook) and every round of a gameplay session's wait on its peer (the barriers, the host's match setup, a host wait), so a game waiting on a slow or silent peer still sends it (`Online/GameAlive.h`). A game that said `gameAlive` and sent none for 30 s (`EngineConfig::game_stall`, counted from its `hello` until the first) has **stopped running**: its recent Ranked sets record it (`ranked_presence.stalled_since`, its last `game-alive`, `docs/spectate-protocol.md` §1.1) until the next one comes. A game without `gameAlive` is never taken so.
- `hello` is limited to 10 per minute per account and shares the per-address ticket limit (30 per 10 s).
- A `create-ticket` on an online connection is answered `create-ticket-resp {error: "Invalid matchmaking request"}`; the connection stays. A room request before `hello` gets `{"type": "error", "error": "Log in again in the launcher."}` and a disconnect.

### Signing a Wii in (instead of `hello`)

A real Wii with no account gets one on a connection of its own (docs/wii.md, "Signing in"; `mm::wii_signin`):

| Message | Meaning |
| --- | --- |
| client → server `{"type": "wii-signin", "kx": "<64 hex>"}` | The first message of the connection, and its only one. `kx`: an X25519 public key made for this sign-in. |
| server → client `{"type": "wii-signin-code", "code": "012345"}` | The digits to show, for `brawlonline.net/wii/signin/#012345`. Again with new digits when they ran out (10 minutes), three codes in all. |
| server → client `{"type": "wii-signin-code", "error": "The code ran out."}` | It is over (also `Too many codes. Wait a moment.`, `This account is banned.`); mm closes the connection. |
| server → client `{"type": "wii-signin-account", "kx": "<64 hex>", "box": "<hex>"}` | Somebody logged in entered the digits; mm closes the connection. `box` is a chat box (docs/chat-protocol.md section 4) for the pair key of the two `kx`, group `wii-signin`, both uids nil, sequence number 1 and an empty signature. Its text is four lines: uid, play key, connect code, display name. |

Closing the connection ends its code.

### Accounts calls

A real Wii's game has no HTTPS. What the PC client sends the accounts service for Ranked, a Wii sends mm on its online
connection, after `hello`; mm asks accounts over loopback (`MM_ACCOUNTS_URL`; `common::account_call`,
`mm::account_calls`).

| Message | Meaning |
| --- | --- |
| client → server `{"type": "account-call", "id": 7, "call": "report-game", "body": {…}}` | `id`: the client's own number. `call`: `report-game` (`POST /v1/ranked/report-game`), `report-leave` (`POST /v1/ranked/report-leave`), `result` (`GET /v1/ranked/result`; `body.matchId`), `rank` (the `rank` of `GET /user/{uid}`; no body). `body`: what that endpoint takes; mm fills in `uid`, `playKey`, `engine` and `engineVersion` from the connection's sign-in, whatever the client wrote there. |
| server → client `{"type": "account-call-resp", "id": 7, "code": 200, "body": {…}}` | accounts' HTTP status and answer. `503`: accounts did not answer, send it again later. `429`: more than 90 calls a minute from the account. |

An unreadable call gets `room-error {"op": "account-call"}`; the connection stays.

### Requests (client → server, after `hello`)

| Message | Who | When | Effect |
|---|---|---|---|
| `{"type": "room-create", "public": true, "ruleset": "BCDFGH", "remembered": true}` | anyone | any time | A new room, the sender in slot 1 as host, slots 1-2 open, 3-4 closed. `public` is optional (default true); with `public: false`, `friends: true` or `invite: true` (2026-12-30, optional, as in `room-public` below) makes it friends only or invite only from the start. Leaves the sender's old room first. `ruleset` (the launcher's box, a published ruleset's code) or `remembered: true` (the game's own Create Room: the account's remembered ruleset, `docs/design/room-rules.md` decision 11) is looked up after the room is made; the room plays P+'s default until then, and an unknown code answers `room-error` `Ruleset not found.`. |
| `{"type": "room-ruleset", "code": "BCDFGH"}` | host | between games, no set on | The room plays that published ruleset (`code: null`: P+'s default); it also becomes the host's remembered ruleset. Takes back every ready; ends a finished set's score. |
| `{"type": "room-result", "game": 2, "winnerSide": 0, "stage": 33}` | a set's player | in its session | A game of the room's set as this player's game saw it end (`winnerSide` 0 / 1, 254 a draw, 253 quit with the pause screen's L+R+A+START: the game did not happen; side 0 is the one with the lower slot). Once everyone agrees on 253 the set plays that game again from its first step, its "match started" cleared (leaving before the replay does not lose it). It counts once every player of the set who is in the room reported the same; different reports pause the set. Sent by Dolphin. |
| `{"type": "room-step", "game": 2, "actions": [[2, 3], [33]], "matchStarted": false}` | a set's player | in its session | The set's game being set up as this player's game sees it: each side's struck / banned / picked stages in order (at most 64 each) and whether its match has started. The server keeps the longest lists, so a session started again after a player left goes on from the same step (the ticket's `set.actions`); a player who leaves once the match started loses that game. Sent by Dolphin whenever they change. No answer. |
| `{"type": "room-best-of", "bestOf": 3}` | host | between games, no set on | The room plays sets of 3, 5 or 7 games, or none (0); any room takes it, and a set is played when the room makes two sides (decision G). Like `room-rules` it makes the ruleset custom (`basedOn` the published one) and takes back every ready; a set turned on gets Ranked's format where the ruleset has none (strikes [1, 2, 1] over five starters, 2 bans, Dave's rule). |
| `{"type": "room-set", "action": "resume"}` | host | between games | `resume`: a set paused by reports that differed (`canResume`) plays that game again. `restart` (the game's RULES > SET > End set): any set that is on ends with no result, also between a running set's games (its session on the CSS or stage select; refused once that game's match started, `room-step`; the players' Dolphins end the session when the set is gone from `room-state`) (nobody wins it; the games played stay as played; a player away no longer holds a slot, and the room's old public / private comes back); the next all-ready starts a new one. A player who left needs no host action. |
| `{"type": "room-rulesets"}` | anyone | any time | The rulesets to offer in the game's Ruleset line: answered with `{"type": "ruleset-list", "rulesets": [{"code", "name", "version", "by", "bestOf"}]}`, the player's recent rulesets (newest first), then their own published ones that are not hidden, each once, at most 15, only those the room's build plays (its own `game`, every stage on its stage select: what `room-ruleset` takes; outside a room the player's game's; bug fix 2026-12-10, before it listed every game's) (`room-error` `Rulesets unavailable. Try later.` when the database fails). |
| `{"type": "room-join", "code": "KFQB"}` | anyone | any time | Takes the lowest open, empty slot. The code is matched case- and width-insensitively (`kfqb`, `ＫＦＱＢ`). Leaves the sender's old room first. Joining the room one is in answers its state. |
| `{"type": "room-leave"}` | member | any time | Leaves (answered with `room-left`). |
| `{"type": "room-slot", "slot": 3, "open": true}` | host | between games | Opens or closes slot 1-4. Closing an occupied slot removes its player ("Removed from the room."), who may join again once a slot is open. |
| `{"type": "room-teams", "on": true, "colors": false, "random": false}` | host | between games | The Teams switch. `colors` (2026-10-21; missing: false): with `on`, every player in their team's costume (P+'s TEAM BATTLE); else P+'s rainbow TEAM BATTLE (any costume, a team glow). `random` (2026-11-30; missing: false): with `on`, RANDOM, teams mm deals ([rooms.md](design/rooms.md) #11), in the kind `colors` says (2026-12-01; until then `colors` was ignored with it: the rainbow TEAM BATTLE only); switching to it deals, from one RANDOM to the other does not. Changing any clears everyone's ready. |
| `{"type": "room-public", "public": false, "friends": true}` | host | any time | Public, friends only or private (a private room is joinable by code only). `friends` (2026-11-14, optional, only with `public: false`): listed in the launcher to the friends of the room's players (`docs/design/friends.md`), joinable by code like a private room. `invite` (2026-12-17, optional, only with `public: false`, wins over `friends`): invite only (`docs/design/rooms.md` §1.5), never listed, and `room-join` takes only players who have been in the room or accepted a launcher invite to it (accounts tells mm: `POST /room-invite` below). |
| `{"type": "room-ready", "ready": true, "character": 12, "costume": 0, "stocks": 3}` | member | not during the start, not while still in the last game | START on the CSS (lock-in) or taking it back. `character` and `costume` are optional numbers 0-255 the server only passes on; they are shown to the others, ready or not: with `ready: false` they are the coin the player has put down on the CSS (no `character`: the coin is in the hand), so the others see the pick before START (2026-10-18; withheld from the others in a set's blind game 1). A ready also plays again (clears `sittingOut`); refused for a player outside a set that is on (`Wait for the set to end.`). `stocks` (2026-10-15, optional, 1-99): under the rules' `stockControl`, the stock count the player picked on their panel's STOCKS box (none picked: left out); shown to the others as `character` is (also withheld in a blind pick), and only while the rules have stock control. The match takes each player's count from the game's own lock-in exchange, not from here. `hp` (2026-10-27, optional, 1-999): with the rules' `special.stamina: "stamina"`, the HP the player picked on their panel's box; shown to the others as `stocks` is. `skin` (2026-12-23, optional): the ids of the skin the pick has on (docs/design/skins-library.md §8.1), 1 to 4 parts of 12 lower-case hex digits; anything else counts as none. It is in the player's `room-state` entry (`"skin"`, left out when none), shown and withheld as `costume` is, and a member with the same skin on shows it on the panel. |
| `{"type": "room-team", "team": 1}` | member | not during the start, not while still in the last game | 0 red, 1 blue, 2 green. New members get red, blue, green, red by slot. |
| `{"type": "room-back", "pickers": 2, "wins": [1, 0, 0, 0]}` | member | after a game | This player is back on the room's CSS. `pickers` (2026-10-18, optional, 0-15): the ports (bits) that pick the next game's stage as this player's game saw it end (the loser; 0 none). The server keeps the last one a player of that game sends, without the ports of players who left meanwhile, and carries it to the next game (`room-state.pickers`). `wins` (2026-11-30, bug report #196, optional, 4 numbers 0-255 by slot): the games each slot won in this player's session of the room's game (several: a set, a runback; a team battle counts for each of the winning team); none from a player who left a 3-4 player match with the pause screen's quit (they did not see it end). The server takes the lowest count per slot of the game's players' reports and adds it to each of them still in their slot when the game is over (`room-state` players' `wins`). |
| `{"type": "room-format", "stageChoice": "strike", "strikes": [1, 2, 1], "bans": 0, "dsr": false, "alternateStages": true}` | host | between games, no set on | The rules menu's MATCH SETUP page (2026-10-27, `docs/design/special-rules.md` §4): the room's ruleset's stage choice, strike pattern, bans, DSR and alternate stages. Normalized and validated as a ruleset (`The room's stages can't play that.` otherwise); the room becomes Custom and every ready is taken back. |
| `{"type": "room-sit-out", "slot": 3, "sitOut": true}` | the player in `slot` for themselves; the host for anyone | not during the start; not for a player still in the last game; not while a set is on | SIT OUT (2026-10-18, `docs/design/rooms.md` §1.2): the player sits out the room's games (the others start without them) or plays again. Sitting out takes their ready back. It lasts until they play again (this, or a ready). Refused while a set is on: `Wait for the set to end.`. |
| `{"type": "room-watch", "want": true, "watching": false}` | member | any time | Watching the room's game from the room CSS (2026-10-19, `docs/design/rooms.md` §1.3; both fields optional, at least one). `want`: send this member the room's games they are not in, on the watch channel (below), from now on; `false` stops the one being sent (the player left it early) until `true` again. The game sends it once per connection, so a member who goes straight from one room to another (a join or a create from inside a room) keeps it (2026-11-24; before, the new room's `false` meant they never watched its games). `watching`: this member's game shows one of them now. While watching, the member is not waited for (`playing` leaves them out, like sitting out), their ready is taken back, and room-state shows `watching`. It ends with `watching: false`, a ready, leaving, or 30 s after the room's game is over with no other game going on (a game that never said it is back). No answer; `watching` changes are broadcast. |
| `{"type": "room-results", "on": true}` | member | any time; changes nothing during the start or while still in the last game | This member is on Brawl's results screen after the last game (2027-01-01, their own setting, `docs/game-code.md` §11, Results screen), or has left it. Only shown: the next game waits for them as for anyone who is not ready. Their `room-ready`, a new game and 90 s end it too. Dolphin sends it after its `room-back`. Also in a 2v2 party. |
| `{"type": "room-unreachable", "matchId": "mode.room-KFQB-…", "slots": [4]}` | member | after a failed connect | This player's P2P connect to these members (slots 1-4, at most 3) timed out in the room's game `matchId`. Sent by Dolphin before its `room-back`. Each new pair goes to every member as `room-unreachable` (below); the pair again (the other side's report), the sender's own slot, another game's `matchId` or a game that is over change nothing. No answer. |
| `{"type": "room-rules", "rules": {...}}` | host | between games | The room's match rules (`common::rules::MatchRules`, `docs/design/room-rules.md` §3; missing fields are P+'s defaults, unknown ones and bad values are refused). A change takes back everyone's ready; the same rules again change nothing. A new room has Direct's rules. |
| `{"type": "speed-check", "mode": "ranked", "windows": [59.94, 59.9, 59.93, 59.94], "gaps": 0, "backend": "D3D12"}` | anyone | after a search's time in the waiting room | This PC's frame rate in Brawl's Online Training room while an Unranked or Ranked search waited there (2026-10-22, `docs/design/speed-check.md`): frames a second over each 300-frame window (1-4), gaps of over 1 s that started a window again, Dolphin's video backend. mm records it (`speed_checks`, at most 3 a minute per account), nothing more for now. No answer, also to a bad one. Sent by Dolphin. |

A request that is refused changes nothing and is answered with `room-error`. Malformed requests (wrong types, slot 0 or 5, team 3, unknown `room-*` types) get `room-error {"op": "invalid", "error": "Invalid matchmaking request"}`; the connection stays.

### Messages (server → client)

**`room-state`**, to every member after every change, personalised by `you` and `statusText`:

```json
{
  "type": "room-state", "code": "KFQB", "public": true, "teams": false,   (+ "friends": true / "invite": true when set)
  "mode": "1v1", "status": "waiting", "you": 2, "host": 1,
  "slots": [
    {"slot": 1, "open": true, "host": true, "player": {"displayName": "alice", "connectCode": "ALIC#4", "ready": true, "team": 0, "character": 12, "costume": 0, "stocks": 3, "inGame": false}},
    {"slot": 2, "open": true, "host": false, "player": {"displayName": "bob", "connectCode": "BO#77", "ready": false, "team": 1, "character": null, "costume": null, "inGame": false}},
    {"slot": 3, "open": false, "host": false, "player": null},
    {"slot": 4, "open": false, "host": false, "player": null}
  ],
  "statusText": "Waiting on: bob",
  "rules": {"style": "stock", "stocks": 4, "timeMinutes": 8, "damageRatio": 1.0, "teamAttack": true,
            "pause": "normal", "itemFrequency": 0, "itemSwitch": [0, 4, 0, 0, 0, 0, 0, 0],
            "hazards": false, "autoLCancel": false, "inputAssist": false}
}
```

- `stocks` is there only under the rules' `stockControl`, for a ready player who picked a count (an older client ignores it).
- `rules.stockControl` is written only when `true` (`docs/rulesets-protocol.md`); `rules.special` and `rules.staminaType` only when used (2026-10-27).
- `hp` (each player, 2026-10-27) is there only in a stamina room, for a ready player who picked one.
- `ruleset.strikes`, `ruleset.bans` and `ruleset.dsr` (2026-10-27, for the MATCH SETUP page) are left out when empty, 0 or false.
- `teamColors` (2026-10-21): with `teams`, every player plays in their team's costume; false (or missing, an older mm): the rainbow team battle.
- `randomTeams` (2026-11-30): with `teams`, RANDOM: the teams mm deals, in the teams' costumes with `teamColors` (2026-12-01; never with it before), else in the rainbow team battle, when the host picks it and every time the room is back from a game (a set's when it is over); the players' `team`s are the deal.
- `mode`: from the players who play (not sitting out), or the open slots while fewer than two play: `1v1` with two (the Teams switch has no effect then), `teams` with Teams on and three or four, else `ffa`.
- `wins` (each player, 2026-11-30, bug report #196; written only when not 0): the games the player won in the room since they joined it, set games included (a team battle: each player of the winning team), from the `room-back.wins` of the room's games; leaving the room ends it. Their panel's win stars. Not in a 2v2 party.
- `sittingOut` (each player, 2026-10-18): the player sits out (their SIT OUT, or outside a set that is on). An older mm sends none: the client then sends no pick before the ready.
- `watching` (each player, 2026-10-19, written only when true): the player watches the room's game from the room CSS (`room-watch`); the next game does not wait for them.
- `results` (each player, 2027-01-01, written only when true): the player is on the results screen (`room-results`); `statusText` names them so ("Waiting on: NAME (results)").
- `pickers` (2026-10-18, optional, 0-15): the ports that pick the next game's stage: the last game's loser (`room-back.pickers`) when they play it, else one of its players, drawn once per game so every member shows the same; it moves when players sit out or play again (and whoever gained or lost the pick has their ready taken back, their lock-in said whether they pick). Absent: no report yet, or a ruleset that leaves no stage to the loser; the client then uses its own. With `anyone-picks` (2026-10-29): every player of the next game (never one who sits out), game 1 too, whatever `room-back` reported.
- `status`: `waiting`, `starting` (tickets coming in), `in-game` (until every player of the game is back).
- `slot` is the in-game port and stays the same for the life of the room; gaps are allowed.
- `statusText` is the CSS status line (`docs/design/rooms.md` §3), short enough for the game's line (unit-tested like the other messages):

| Situation | `statusText` |
|---|---|
| Only the receiver is in the room | `Waiting for players` |
| Everyone but one sits out | `Need 2 players` |
| Some players are not ready (those sitting out are not waited for; nor are open slots) | `Waiting on: bob, carol` (names that do not fit become `+N`) |
| Teams, three or more players, all one colour | `Pick different teams` |
| The start is under way | `Starting the game` |
| The room plays, the receiver is in the game | `In game` |
| The room plays, the receiver is not (joined during the game, or came back early) | `Waiting for the game to end` |

`room-state` also carries what the room plays and its set (`docs/design/room-rules.md`):

```json
  "ruleset": {"code": "BCDFGH", "name": "NorCal Weekly", "version": 3, "by": "sarah", "basedOn": null,
              "bestOf": 3, "stageChoice": "loser-picks",
              "stages": {"starters": [1, 2, 33, 45, 46], "counterpicks": [3, 4, 5, 6, 9, 12, 13, 28, 31, 35]}},
  "set": {"bestOf": 3, "game": 2, "score": [1, 0], "sides": [1, 2], "members": [[1], [2]], "paused": false,
          "waitingFor": null, "canResume": false, "finished": false}
```

- `room-stages {stages: {starters, counterpicks}, stageChoice?}` (host, between games, no set on; the game's STAGE SWITCH): the room's stage lists, and the loser's choice between `loser-picks` and `loser-picks-list` (only when the ruleset's is one of those two; absent: as it is). It needs a starter ("Make at least one stage a starter."); a strike pattern that no longer fits becomes the default one; like `room-rules` it makes the room's ruleset Custom and takes back every ready.
- `ruleset.stages`: the ruleset's stage lists (`common::rules::StageLists`); the game shows and holds the loser's pick to them (Dolphin's SESSION `RoomStages`, `rooms-game-interface.md`). An mm from before it sends none: the game's own stage select.
- `ruleset.code` null: P+'s default, or custom rules (`name` "Custom", `basedOn` "NorCal Weekly v3" when they were made from a published one: the host's `room-rules` turns a published ruleset into custom rules).
- Any ruleset plays in any room (`docs/design/room-rules.md` decision G): a set, or striking every game, needs the room to make two sides (two players, or two teams of two with Teams on); elsewhere its games are single games on a random stage of the ruleset's, and while nobody is ready the status line says "Sets need 1v1 or 2v2" / "Strikes need 1v1 or 2v2". Nothing waits for it.
- `set` while the ruleset plays one (`bestOf` 3/5/7) and the room makes two sides (two players, or four on two teams of two by colour, Teams on): made at the first start, kept across the room's games until someone has `bestOf / 2 + 1` wins (`finished`, `winner` the side; the score and "alice wins the set 2-1" (a team: "alice & bo wins the set 2-1"; too wide: "Set over: 2-1") stay until someone readies for the next set) or the host ends it (RULES > SET > End set: no result). A rules, ruleset or Teams change, or a set player leaving, after a finished set clears it (the next set starts 0-0). `sides` are each side's first (lowest) slot, `members` each side's slots; in 2v2 either teammate strikes, bans and picks (the session host's game decides between their presses, `docs/design/room-rules.md`). While it is on, slots, Teams, rules, the ruleset and the set's length wait (`End the set first (RULES > SET).`).
- A set player who leaves (or whose connection drops) pauses it (`waitingFor`, "Set paused: bob left"): the room turns private, their slot is kept for their account, and when they join again the set goes on by itself and the room is public again if it was (the host's PUBLIC / PRIVATE while it waits is what it goes back to). Leaving once the game's match started (`room-step`) loses that game for their side. The host closing a held slot forfeits the set for that side (a 1v1 room keeps the slot open); closing a set player's slot (a kick) forfeits too. Reports that differ pause it until the host resumes (the game is played again) or ends it ("Results differ: host decides"). In game 1 the others' `character` is withheld (a blind pick).

**Watching the room's game** (2026-10-19, `docs/design/rooms.md` §1.3). To every member that wants it (`room-watch {want: true}`) and is not in the room's game, mm sends that game's upload as it keeps it (exactly the chunks spectators get, `docs/spectate-protocol.md` §1-2) on **channel 2**, reliable, binary. Each packet is one byte of kind, then:

| Kind | Body |
|---|---|
| 1 begin | UTF-8 JSON `{"matchId", "number", "uid"}`: a game of the match starts (`uid`: the replay's `game_uid`, 32 hex); its chunks follow |
| 2 chunk | the chunk's index in its game (u32 little-endian, from 0), then the chunk as uploaded, its 20-byte header included |
| 3 end | UTF-8 JSON `{"matchId", "uid", "bad"?}`: the game's `ENDG` came, or with `bad` nothing more of it comes (its upload was cut) |

A watcher starts with the game being played, its chunks so far first (at most 64 KB a tick), then each one as it is kept; a set's next game follows in the same match; the room's next game follows once the one being sent is complete (the upload runs behind the players, so a game's end may come after the room's next game started). A member who joins during a game is a watcher at once. Nothing comes for a game that is not streamed (`MM_SPECTATE` off, or every player's "Show my games on the Spectate tab" off). The game rebuilds a `.brep` from the packets (the 32-byte header with the game's uid, then the chunks) and checks it as any replay (`Online/RoomWatch.cpp`).

**`room-error`**, to the sender: `{"type": "room-error", "op": "room-join", "error": "This room is full."}`. `op` is the request's type (`room-start` when a start failed, `invalid` for malformed requests).

**`room-left`**, to a member who is no longer in the room: `{"type": "room-left", "code": "KFQB"}` after `room-leave`, or with `"reason": "Removed from the room."` after the host closed their slot. Members whose connection dropped are not told.

**`room-start`**, to every player of the game: `{"type": "room-start", "code": "KFQB", "matchId": "mode.room-KFQB-2026-10-09T15:00:00.000Z-1", "timeoutSecs": 15, "players": [1, 3], "host": 1, "pickers": 4}`. Send the room game ticket now (section 3). `players` (2026-10-18): the slots that play it; members sitting it out get no `room-start` and send no ticket (an older client that gets one anyway is refused `You are not in this game.`). `host`: the game's decider, the room's host if they play it, else its earliest-joined player. `pickers`: as `room-state.pickers` at the start. All three are absent from an older mm (every member plays, the room's host decides, each client its own pickers).

**`room-unreachable`**, to every member when a member reported a pair that is new for the game: `{"type": "room-unreachable", "code": "KFQB", "matchId": "mode.room-KFQB-…", "pairs": [[1, 4]]}`, every pair of slots (lower first) reported so far in that game. mm logs each one (`room pair could not connect`, both connect codes). Dolphin ends its part in that game if its match has not started (the others' sessions would wait for a player who never comes), shows `No connection between <name> and <name>.` on the CSS line, and adds `<name> and <name> couldn't connect to each other. A VPN or firewall can block it.` to the room's chat, once per pair (prod 2026-10-14: a VPN's player and the host of a 4-player room could not connect; the other two waited on the CSS until they closed Dolphin, and the room looked broken).

**`error`**: `{"type": "error", "error": "…"}`, fatal, followed by a disconnect.

### Errors

| Situation | Text |
|---|---|
| A code that is no live room (or is not 4 letters of the 20) | `Room not found.` |
| No open, empty slot | `This room is full.` |
| An invite-only room, from a player never in it and with no accepted launcher invite to it (2026-12-17) | `This room is invite only.` |
| The host removed this player | `Removed from the room.` |
| A host-only request from someone else | `Only the host can do that.` |
| Slots or Teams during a start or a game | `Wait for the game to end.` |
| The host closes their own slot | `You can't close your own slot.` |
| Closing an empty slot would leave fewer than 2 open | `At least 2 slots stay open.` |
| A room request from someone in no room | `You are not in a room.` |
| Ready, team or SIT OUT during the start | `The game is starting.` |
| SIT OUT while a set is on, or a ready from outside it | `Wait for the set to end.` |
| A game ticket from a member who does not play that game | `You are not in this game.` |
| More than 5 rooms a minute or 30 an hour (per account) | `Too many rooms. Wait a moment.` |
| More than 10 joins a minute or 60 an hour (per account, counted before the code is looked up) | `Too many tries. Wait a moment.` |
| More than 40 room requests in 10 s (per connection) | `Too many requests. Wait a moment.` |
| The server holds 10,000 rooms | `No rooms free. Try later.` |
| A start that waited 15 s for a ticket (`MM_ROOM_START_TIMEOUT_SECS`) | `<code> didn't connect in time.` (the first missing player's connect code) |
| A member left during the start | `A player left the room.` |
| Version, login, ban, no code | the ticket texts (`server/README.md`) |

### 2v2 parties (2026-11-02, `docs/design/2v2.md`)

A 2v2 party is a room of kind `twos`: `{"type": "room-create", "kind": "twos"}` makes one (private, two slots, no ruleset; its own limit, 20 a minute and 300 an hour per account), and `room-join` with its code joins it (`This party is full.`, `In a game. Try again after.`, a room code: `That's not a 2v2 party code.`; a party joining a party moves the joiner, and two players entering each other's codes at once end up together: the second join is a no-op). Its `room` state has `"kind": "twos"`; `status` `"searching"` while its players search the 2v2 queue together (`create-ticket` mode 5 with `code` = the party's code, sent by every player of it; the match takes both or neither). Only `room-ready` / `room-back` / `room-leave` apply (others: `Not in a 2v2 party.`). When a 2v2 group ends before its first game (a player could not connect), mm pushes `{"type": "twos-off", "matchId": ...}` and the others search again (`requeue`, `avoid`, `after`). The social channel's own room (`room` in `GET /v1/social`) has `"twos": true` for a party: the launcher's envelope says "Invite to your 2v2". 2v2 matches are in `/v1/me/matches` (`mode=twos`, and `all`; 2026-11-03): mode `twos`, `games` the rated games, each player's `wins` the games their team won. `GET /v1/rooms` `queues` and `playing` have `twos`.

A tournament set's room is a room of kind `tournament` (`docs/design/tournaments.md` §10.1). No player makes it: accounts tells mm which ones to keep (`PUT /tournament-rooms` on mm's status listener, loopback only; the whole list each time: `[{key, sides: [[uid..], [uid..]], ruleset, bestOf, held, score, lastWinner, wonOn, counted, code}]`; `code`: the one the room had, taken again if mm lost its rooms). A room no longer in the list is over: empty it closes; with players in it, it stays a `tournament` room in which nothing starts (`statusText`: the set's result, or `The set is over`) until they leave, and it is the room of the next set in the list with the same players (the same set opened again, or another one, from 0-0) while one of them is in it. It has an ordinary room code, is in no list, and stays while it is empty. `room-join` with its code lets in only the set's players (anyone else: `Room not found.`), each in their own slot (singles 1 and 2; doubles the first side in 1 and 2, the second in 3 and 4, Teams on); the first one in is its host. Its `room` state has `"kind": "tournament"`, and its `ruleset.name` is `Tournament Ruleset`, or `Altered Ruleset` once its host changed what the tournament gave it. `room-slot`, `room-teams`, `room-team`, `room-public`, `room-sit-out`, `room-set` and `room-best-of` are refused (`Disabled in a set.`); rules, stages, the format and `room-ruleset` are the host's as in any room (another ruleset keeps the set's length). Nothing starts while it is held (its `statusText` is then `Wait for stream`, or `Results differ: TO decides` for a dispute), while one of its players is missing, or once the set has its winner. The game offers its games to spectators, listed, whatever the player's StreamGames setting, and mm records the set's key with each game (`mm_matches.tournament`). Its set takes the tournament's count of the games (`score`, with `lastWinner` and `wonOn` for the next game's bans, pick and "no stage you won on"; no `lastWinner` after game 1: the next game is struck from the start, as after a draw) while the room is on its character select. mm's `GET /status` lists these rooms for accounts in `tournamentRooms` (`{key, code, here, ready, idle, waiting, starting, playing, wins, games: [{winner, stage, characters}], quitStage, altered}`); `GET /v1/rooms` never has them.

**The pair room** (2026-11-03, `docs/design/2v2.md`): a party whose two players both search and whose games both said `pairRoom` in their `hello` has `"pairRoom": true` in its `room` state (written only when true). Each game then sends a **party ticket** besides its 2v2 ticket, from a port of its own: `create-ticket` mode 3 with `code` = the party's code (as a room game's ticket). It replaces no ticket, skips the account's ticket interval and ends no match chat. Once both players' party tickets are in, each gets `get-ticket-resp` with the two of them on their slots' ports (`isHost` the party's host), `matchId` `mode.pair-<code>-<time>-<n>`, `stages` `[55]` (the Training Room), `items` 0 and `rules` a time match with no time limit (`{"style": "time", "timeMinutes": 0, ...}`, which no ruleset may have). Nothing of it is recorded: no `mm_matches` row, no live game, no chat group, no queue or `playing` count (the 2v2 tickets still count in `queues`). A party ticket fails (`Your party is not searching.`) unless `pairRoom` holds; a waiting one fails as the party's search ends (`bob cancelled`, `bob left`, `In a game. Try again after.`).

## 3. Starting a game

The room starts by itself once **two or more members play (not sitting out), every one of them is ready, nobody is still in the last game** and, with Teams on and three or more players, not everyone among them is on one colour. Empty open slots are not waited for (until 2026-10-18 they were). Then:

1. mm sends `room-start` to every member; `status` is `starting`; no request can change the room except leaving and the public flag.
2. Each member's game opens a **new** ENet host on its P2P port (Slippi's `41000 + rand % 10000`, or the forced port) and sends the ordinary ticket from it, keeping the online connection open:

   ```json
   {"type": "create-ticket", "user": {"uid": "…", "playKey": "…", "connectCode": "…", "displayName": "…"},
    "search": {"mode": 3, "connectCode": [130, 106, 130, 101, 130, 112, 130, 97]},
    "appVersion": "0.1.0", "platform": "win", "engine": "dolphin", "engineVersion": "v0.1.0",
    "ipAddressLan": "192.168.1.20:41234"}
   ```

   `search.connectCode` is the room code as the keypad's Shift-JIS bytes (full width, as Direct sends a connect code) or plain ASCII. mm answers `create-ticket-resp {}`, or an error (`Room not found.`, `You are not in this room.`, `The room is not starting a game.`).
3. Once every member's ticket is in (a room's set: its one session plays every game of the set, from `set.game`; the ticket's `set` carries the format, the score so far, each side's `members` (ports) and the steps of `set.game` made so far (`actions`, from `room-step`), `common::proto::SetTicket`; the ticket's `rules` and `stages` are the room's ruleset's), mm records the game in `mm_matches` (mode 3; `room_code`, `room_mode` `1v1`/`ffa`/`teams`, per player `ports` and, in a team battle, `teams`, and a published ruleset's `ruleset_code`, `ruleset_name`, `ruleset_version` and `ruleset_hash`, `migrations/0009_match_rulesets.sql`) and each member gets one `get-ticket-resp` in Slippi's shape: `matchId` (`mode.room-<code>-…`), `isHost` true for the room's host (the session's decider), `players` with every member (`port` = slot, `isLocalPlayer`, `ipAddress` as mm saw the ticket, so the NAT mapping of the P2P port, `ipAddressLan`), and Direct's `stages`, `items` and `rules` (the match rules, `server/crates/common/src/rules.rs`; rooms play like Direct: game 1 random from the list, then the loser picks; host-set room rules are `docs/design/room-rules.md`), `pickFromStages: true` when the ruleset's loser picks from the list (`loser-picks-list`): the session's host then plays a pick only if it is one of `stages`, and draws the stage otherwise; and `alternateStages: true` when the ruleset has alternate stages on (2026-10-19; P+ default has them on since 2026-10-27): the host plays a pick's held L/R/Z layout (`asl`), the loser's and a set's counterpick. Without it every pick is played on its normal layout (`asl` 0). Direct and Teams tickets always have it (their loser's pick is Slippi's, unrestricted); Unranked and Ranked never. The ticket connections are closed after 1 s, as after any match. `status` becomes `in-game`, every player's `inGame` is true and `ready` false.
4. The game does what `Matchmaking.cpp` already does for Teams: disconnect from mm, connect to every remote from the P2P port within 8 s (Slippi's LAN rule per peer), and on failure report "Could not connect to players: …" (no requeue in mode 3) and send `room-unreachable` with the players it could not reach. Then the N-player session. A player who connected to everyone starts its session at once; if another player is never heard from in it (that player's own connect failed), the session gives up after 20 s (`PEER_NEVER_HEARD_TIMEOUT_MS`, `Online/Timeouts.h`) with "Could not connect to players: …"; normally the server's `room-unreachable` ends it first. Tests: `PPR_TEST_P2P_BLOCK=<connect code>,…` makes a Dolphin drop every P2P connect packet from those players (set on both of a pair), `PPR_TEST_ROOM_NO_UNREACHABLE=1` keeps it from sending `room-unreachable` (`harness/tests/test_rooms_game.py::test_room_pair_that_cannot_connect`).
5. After the game (or after a failed connect), each game sends `room-back` and is on the room's CSS again, characters kept, ready cleared. When nobody is in the game any more, `status` is `waiting`. A game that never says `room-back` is taken to be over after 30 minutes.

If a ticket is missing after 15 s, or a member leaves during the start, the tickets that did come in get `get-ticket-resp {error}`, every member gets `room-error {op: "room-start"}`, the room is `waiting` and everyone has to ready up again.

**Joining during a game.** Into any open, empty slot (also one a player whose game closed left). The joiner waits with `Waiting for the game to end` (they may ready meanwhile) and plays the next game, which waits for them as for anyone who plays. A member who joins during the start is not in that game. A member sitting out who leaves during the start cancels nothing; a player of the game who leaves cancels it.

**Host hand-over.** When the host leaves, the earliest-joined player becomes host (`host` and the slot's `host` flag move). The code stays. The room closes when its last player leaves.

## 4. Launcher endpoints

### `GET /v1/rooms` (accounts)

Session auth (`Authorization: Bearer <sessionToken>`; 401 without it, since the list names players). 60 per minute per account (429 with `Retry-After`). The launcher polls it every 4 s while Home > Overview is open.

```json
{
  "online": 128,
  "rooms": [
    {"code": "KFQB", "host": "alice", "players": 1, "openSlots": 2, "mode": "1v1", "status": "waiting", "names": ["alice"], "joinable": true},
    {"code": "HBPL", "host": "mango", "players": 4, "openSlots": 4, "mode": "teams", "status": "in-game", "names": ["mango", "zain", "cody", "hbox"], "joinable": false}
  ],
  "queues": {"unranked": 6, "ranked": 3},
  "playing": {"unranked": 14, "ranked": 8},
  "queueEta": {"unranked": 28, "ranked": null},
  "updatedAt": "2026-10-09T15:00:00.000Z"
}
```

- `queueEta` (2026-11-14, `docs/design/launcher-redesign.md` §7): how long a search waits now, per queue, in whole seconds: the current UTC hour of the day's median wait over the last 14 days, of the searches from the player's own part of the world (since bug report #1023, 2026-12-24: North America, matched in 10 seconds, is most of the searches, and a player in Sydney who waits 5 minutes was shown its number). mm writes each search's area (`queue_searches.area`: `na`, `sa`, `eu`, `africa`, `asia`, `oceania`, from the ticket's GeoIP place); a player's area is their newest search's, and an area's hour with under 30 searches is read together with the hours around it, up to the whole day. A player with no placed search in the 14 days gets everyone's, exactly `pp-admin stats`' ETA column (`accounts::queue_stats`, which `stats` uses too: tickets joined into searches, searches given up counted as still waiting when they stopped). `null` ("10+ min") when most searches that hour gave up (`stats`' "never"), the median is 10 minutes or more, or there are under 5 searches. accounts reads the searches when it starts and every 10 minutes after, never for a request; absent until the first read is done (and from an older server).
- `countries` and `mains` by slot (as `names`): each player's flag code and primary main (character key) when they show it beside their name, else null. Only accounts fills them in, from the profiles (P+ rooms only; Brawl Mods rooms have the host's `hostCountry`).
- `wii` by slot (as `names`): true for each player on a real Wii (their `hello`'s platform), absent when nobody is. The launcher draws a small Wii before the name.

- `queues` (2026-10-12): the Unranked and Ranked tickets waiting in mm, for the "X in queue" under Home's Play unranked / Play ranked (Unranked and Ranked not shown since 2026-11-09: an empty queue put players off searching; `twos` still under Play 2v2). Absent from an older mm (accounts then sends zeros).
- `playing` (2026-10-12): the players in an Unranked and a Ranked match, the "X in game" beside "X in queue" (only `twos` shown since 2026-11-09). mm counts the members of the matches' chat groups (`docs/chat-protocol.md` §2) that still have two or more: a player is in from the pairing until their game leaves the online CSS (between games and runbacks too), searches again or closes, and a player whose opponent left is out. Absent from an older mm (zeros).
- `online`: **players whose game is running and logged in**: distinct accounts with an online connection (`hello`). Launchers left open without the game do not count; neither do games that are not logged in.
- Each room also has `ruleset` (`room-state`'s: `code`, `name`, `version`, `by`, `basedOn`, `bestOf`, `stageChoice`, `stages`), so the list can show what it plays Custom rules (`code` null, `name` "Custom" or `basedOn` set) also carry `rules`, their match rules (as `room-state.rules`): with the rest of `ruleset` they are the whole ruleset, which the launcher shows on a click on the list's "Custom" (a published ruleset is looked up by its code; `room-state`'s `ruleset` never has `rules`). An mm before 2026-11-19 sends none, and "Custom" is plain text.
- `name` (2026-10-27, `docs/design/rooms.md` §1.4): the name the room's host gave it, absent when none (the launcher shows "alice's room"). Brawl Mods rooms (`modRooms`, and `GET /v1/mod-rooms/{code}`) have it too.
- `yourRoom` (2026-10-27): the caller's own room, P+ or Brawl Mods, public or private: `{"kind": "pplus" | "mods", "code": "KFQB", "host": true, "name": "friday doubles" | null}`; absent when they are in none. accounts makes it per launcher from mm's internal member lists (`members`, `modMembers`, which it never serves). The launcher pins it in the list and gives its host the pencil.
- `rooms` (2026-11-14): first the friends-only rooms the caller plays in or a friend of theirs plays in (`"friends": true`; mm's status lists them in an internal `friendRooms` that accounts never serves), then the public rooms. The public ones: at most 200, joinable first, then waiting before in game, then fuller, then older. `players` / `openSlots` is what the launcher shows as "players n/N" (N is the number of open slots, the most the room takes). `status` is `waiting` or `in-game` (a starting room is listed as in game). `joinable`: an open slot is empty (also during a game).
- 503 `{"error": {"code": "mm_unavailable", "message": "The matchmaking server is not answering. Try again later."}}` when mm does not answer within 2 s.

### `GET /status` (mm, loopback only)

`POST /room-invite {"code": "KFQB", "uid": "<uuid>"}` on the same listener (2026-12-17): accounts tells mm that the player accepted a launcher invite to that P+ room, which lets them join it while it is invite only (`docs/design/rooms.md` §1.5). 204 once mm's loop has it queued; the loop takes it before the next packet it reads.

The same JSON. Only accounts reads it. `MM_STATUS_LISTEN=off` turns it off (then `/v1/rooms` answers 503). Production needs no new proxy rule (nginx already sends `/v1/` to accounts); mm and accounts run on the same machine, and both defaults (`127.0.0.1:43181`) match. If 43181 is taken there, set `MM_STATUS_LISTEN` and `MM_STATUS_URL` together.

## 5. Launcher and game

The launcher's list (`launcher/src/renderer/pages/home/overview/public_rooms/`) shows host, players n/N, mode, status and every player's name. A full room (no open, empty slot, in game or not) is greyed and cannot be clicked; a room in game with an empty open slot can. The row between the list's header and the list has a **room code box** with Join (left; 2026-10-24) and the ruleset box with Create room (right): a typed code (4 letters of the 20, uppercased as typed; four that aren't a room code turn the box red) goes the same way as a click, for any room, private ones too; a code that is no live room is the game's `Room not found.` as on the keypad. An Other Games room's code (asked first: accounts' `GET /v1/mod-rooms/{code}`) opens the Games page and joins there, as a click on its lobby does; Other Games' own code box hands a P+ room's code (that lookup's 404 `pplus_room`) to the game the same way (bug report #767, 2026-12-16: a player typed their opponents' P+ room codes in Other Games' box and gave out the codes of the P+ rooms they hosted in Other Games, and every join was `Room not found.`). Clicking a room (or Join):

1. **The game is not running** (no netplay Dolphin started by this launcher): the launcher writes `join-room.json` (below), then does exactly what Play does (login, play key on disk, disc image check, launch). If Play stops at a check, the request is removed again. When Dolphin closes, the launcher removes any request the game did not pick up.
2. **Dolphin is open without a game** (its game was stopped and its main window stayed, or Configure's): the launcher writes `quit-if-idle.json` (`{version, id, createdAt}`) and Dolphin's main window, which reads it 4 times a second, answers in `quit-if-idle-answer.json` (`{version, id, result}`): `closing` (no game: it closes, and the launcher goes on as in 1) or `in-game` (a game is running or booting: 3 or 4). `game-status.json` cannot tell: the rooms thread keeps writing it, with the last screen the game showed, until Dolphin exits, so before this (2026-10-18) a click after Stop was `accepted` and nothing happened. A Dolphin from before the answer only deletes the request, closing without a game; in a game the launcher goes on after 4 s. The playback Dolphin (replays, spectating) has its own User folder and is never asked: it is not the game. When the launcher quits in its Launch Project+ mode (Play boots the game, `launchGameOnPlay`), it writes the same request with `"force": true`: Dolphin answers `closing` even in a game, stops it as when its window is closed and exits (2026-10-24); the quit waits for that, and ends a Dolphin that has not closed (one from before `force` answers `in-game`) or that answered nothing. In the Launch Dolphin mode the open Dolphin stays, as before.
3. **The open Dolphin plays another game** (a Brawl Mods build from Other Games, or Project Punch: the launcher started it, so it knows): nothing is written; the launcher shows **"Close Cobalt first, then try again."** (the build's name, or Project Punch). That game has no P+ online plugin and never reports P+'s menus, so Dolphin would hold the request as for a game still booting, answer `accepted`, and nothing happened (bug report #281, 2026-11-11: a Cobalt game in Training, then on its main menu). The same for Direct, Create room and the queues.
4. **The game is running**: the launcher reads `game-status.json`.
   - Fresh (`updatedAt` within 15 s) and `state: "busy"` on any `screen` but `other`: nothing is written; the launcher shows **"Finish your current game first."** Busy on `other` (a menu page the game can't leave from, such as VERSUS' RULES) is the game's to answer, "Go back to the menus first." (bug report #224, 2026-11-04: the launcher said "Finish your current game first." there).
   - Otherwise it writes `join-room.json` and waits up to 5 s for `game-status.json` to answer the request's `id` in `lastRequest`: `accepted` ("Joining room KFQB in your game."), `refused` (busy: "Finish your current game first."; other reasons: the game's `message`).
   - No answer within 5 s (an older Dolphin that writes no status, or a game stuck loading): the launcher removes the request and says "Your game didn't respond. Join in game with the code KFQB."

### Files (in `<Dolphin User folder>/Online/`, next to `user.json`)

**`join-room.json`**, launcher → game, written atomically (a temporary file renamed over it):

```json
{"version": 1, "id": "5b0f3f0e-…", "code": "KFQB", "createdAt": "2026-10-09T15:00:00.000Z"}
```

or, for a **Direct invite** (the player list's "Invite to game" when the inviter is in no room; both launchers write one once the invite is accepted, each naming the *other* player's connect code):

```json
{"version": 1, "id": "5b0f3f0e-…", "kind": "direct", "connectCode": "SARA#123", "createdAt": "2026-10-10T15:00:00.000Z"}
```

| Field | |
|---|---|
| `kind` | Absent or `"room"`: the room request above (`code` required). `"direct"`: a Direct invite (`connectCode` required, `code` ignored). `"create"`: a new room (below; `code` and `connectCode` ignored). `"queue"`: Play unranked / Play ranked (below; `queue` required). Any other value (also another case, `"Create"`): the file is ignored. |
| `connectCode` | The other player's connect code, checked as the server checks codes (`server/crates/common/src/codes.rs`, Dolphin `NormalizeConnectCode`): 2-4 ASCII letters, `#`, 1-4 digits with a value of 1-9999, at most 8 characters as written back; any case and leading zeros are taken (`sara#0123` is `SARA#123`). Anything else (spaces, full-width or non-ASCII characters, a second `#`, not a string) and the file is ignored with a log line. |

A Direct invite follows the room request's rules: the same freshness (3 minutes from `createdAt`), `refused` with "Finish your current game first." while busy ("Go back to the menus first." on other screens), `accepted` at once and held while the game boots until it shows its menus, answered by `id` in `lastRequest`. Also `refused` "That's your own code." for the player's own code (`failed` if it was already accepted during the boot). Accepted while the player is in a room (or joining one), Dolphin leaves the room first. The game then goes to the Direct 1v1 character select (WITH FRIENDS > Direct 1v1) from the menus or any idle online CSS, a room's included, with the code filled in: the status line reads "Select character vs SARA#123", then "Press START to play SARA#123" once a character is picked; START locks in and searches that code with no keypad. Both players search each other's code, so mm pairs them as any Direct match. The code is used for that one search: cancelled, failed or after the set, and after leaving the CSS, Direct works as usual (the code is then in the recent codes). There is no `failed` answer for the search itself; it shows on the CSS as any Direct search does. The game side: `docs/rooms-game-interface.md` (LOCAL `directJoin`).

**Create room** (the launcher's button next to the public rooms list, 2026-10-10):

```json
{"version": 1, "id": "5b0f3f0e-…", "kind": "create", "createdAt": "2026-10-10T15:00:00.000Z"}
```

It does what WITH FRIENDS > Create Room does: a **public** room (the in-game default; `"public": false` makes it private, from the website's CREATE PRIVATE ROOM, 2026-10-24, or Create room's menu; with `"friends": true` or `"invite": true` beside it, 2026-12-30, friends only or invite only, `docs/design/rooms.md` §1.6; a game from before that makes a private room) with the player as host in slot 1 (slots 1-2 open, 3-4 closed), and the game lands on the new room's character select. The same rules as the other requests: 3 minutes from `createdAt`; `refused` "Finish your current game first." while busy, "Go back to the menus first." on other screens; `accepted` at once and held while the game boots until it shows its menus. Accepted, Dolphin leaves any room the player is in (`room-leave`, sent right before the create) and sends `room-create` itself; the game goes to the room CSS from the menus or any idle online CSS (built again as the room's), or stays on a room's CSS, and sends no create of its own. `lastRequest` reads `accepted` as soon as the request is taken; if mm then refuses the create, the same `id` is answered again `failed` with mm's text: "Too many rooms. Wait a moment." (5 creates a minute, 30 an hour per account), "No rooms free. Try later.", or "Can't reach the server." / "Log in in the launcher." after 20 s without an answer. The game then shows the same text in red on the room CSS, out of any room (START there enters a room code, as after a failed Create Room in game).

What the launcher shows (suggested): `accepted`: "Creating a room in your game." (the room's code appears in `game-status.json` `room` once it exists); a later `failed` for the same `id`: its `message`; `refused`: its `message`; no answer in 5 s: "Your game didn't respond. Create the room in game: WITH FRIENDS > Create Room."

**Play unranked / Play ranked** (the launcher's buttons beside Home's Overview tab, 2026-10-12):

```json
{"version": 1, "id": "5b0f3f0e-…", "kind": "queue", "queue": "ranked", "createdAt": "2026-10-12T15:00:00.000Z"}
```

`queue` is `"unranked"`, `"ranked"` or `"twos"` (Play 2v2, 2026-11-02: the 2V2 CSS, the player's own 2v2 party, `docs/design/2v2.md`; LOCAL `directNumber` 4) (anything else, or absent: the file is ignored). The game goes to that mode's character select, as ONLINE > WITH ANYONE > Unranked / Ranked / 2V2 does; it does not search (the player picks a character and presses START). The rules are the Direct invite's: 3 minutes from `createdAt`, `refused` while busy or on other screens, `accepted` at once and held while the game boots until it shows its menus; Dolphin leaves any room first. The game side: `docs/rooms-game-interface.md` (LOCAL `directJoin`, `directNumber` 1 / 2). The launcher says "Your game is going to Ranked."; no answer in 5 s: "Your game didn't respond. In game: Online > With Anyone > Ranked."

`"paired": true` (2026-12-08, with `"unranked"` or `"ranked"`; ignored with `"twos"`) says a launcher search of several games found the opponent (`docs/design/every-game.md` §6, mm holds the two for each other): LOCAL `directNumber` gets bit 0x80 (`QUEUE_PAIRED`), and the game's search on that CSS waits on the CSS instead of the waiting room (training); on Ranked's it starts by itself once a character is placed. Absent or `false`: the plain request. A Dolphin before it ignores the field (a plain request).

**`search-games.json`**, launcher ↔ game (2026-12-08, docs/design/game-switch.md §4.6): the games an Unranked or Ranked search plays, `{"version": 1, "games": [{"key": "Cobalt:…", "name": "Cobalt X"}], "onlyThis": false}`. The launcher writes the list; the game reads it for every search and writes `onlyThis` back when the player presses the character select's games button. Not deleted after reading: the game keeps using it.

**`game-status.json`**, game → launcher, written atomically by Dolphin on every change and at least every 5 s:

```json
{
  "version": 1,
  "state": "idle",
  "screen": "menus",
  "room": null,
  "updatedAt": "2026-10-09T15:00:01.000Z",
  "pid": 12345,
  "lastRequest": {"id": "5b0f3f0e-…", "result": "accepted"}
}
```

| Field | Values |
|---|---|
| `state` | `idle`: the main menus, the online menus, an online CSS that is not searching, or a room's CSS. `busy`: a match (any mode, online or not), a search or connect (Direct, Unranked, Ranked, a room's start), a single-player mode. |
| `screen` | `menus`, `online-css`, `room`, `match`, `searching`, `single-player`, `other` (for logs and later UI). |
| `room` | The room the player is in, or null. |
| `search` | `{mode, games, startedAt}` while an Unranked or Ranked search runs (`docs/design/game-switch.md`): from its start until the game is connected to the opponent, so also through a connect that fails and searches on; absent otherwise, and for 2v2. The launcher holds its match-found sound until it is gone (bug report #1175). |
| `focused` | Whether the game's window is the one in front (2026-12-22); absent from an engine that doesn't say (games from before it). The launcher plays its match-found and room-joined sounds only while it is false (`docs/social-protocol.md`). |
| `lastRequest` | The answer to the last `join-room.json` (a room request, a Direct invite or a create): `accepted`, `refused` (with `message`), or `failed` (with `message`, e.g. the server's "Room not found."). |
| `inputDelay` | `{setting, current, offline, offlineNow, request}`: the Input Delay setting Dolphin plays with (a profile: 0 Normal, -1 Aggressive, -2 Smooth; or 1-9 frames), the running game's delay (null when no game runs: a P+ game or an Other Games room's session), the offline input delay's frames (`[Online] OfflineInputDelay`, 0-9) and those the controllers have now (0 while anything online runs), and the `id` of the last `input-delay.json` taken (null for none). The launcher keeps `current` as the last online game's delay (`lastOnlineInputDelay`), which the offline delay matches on Automatic. |
| `scene` | The game's current scene (`scSelCharacter`, `scSelStage`, `scMelee`, ...), read twice a second in P+ (2026-11-24); null before the first read. The launcher's Discord activity says Character Select / Stage Select from it. |
| `game` | While a match is played: the online game that started, as the replay's INFO has it (`mode`, `gameIndex`, `stageId`, `isTeams`, `startTime`, `players` with names, codes and characters, `recorder.port` = this player's), set at every online game's barrier whether it is recorded or not; null otherwise. For the Discord activity's stage and the 2v2 partner. |

**`input-delay.json`**, launcher → game (2026-10-20, the user's: the launcher's Input Delay while Dolphin is open, mid-game too, everywhere), written atomically when the setting changes while the netplay Dolphin runs (Play, a room, Other Games):

```json
{"version": 1, "id": "5b0f3f0e-…", "inputDelay": 3, "offlineDelay": 2, "createdAt": "2026-10-20T15:00:00.000Z"}
```

`inputDelay` is a profile (0 Normal, -1 Aggressive, -2 Smooth), 1-9 frames or -3 for 0 frames (every mode since 2026-10-23; before, Direct and rooms only); anything else, a missing `id` or another `version`, and the file is ignored with a log line. The rooms thread reads it within 500 ms, deletes it and: keeps the setting (Dolphin's `[Online] InputDelay`, so Dolphin's own save of its settings keeps it; the launcher has written Dolphin.ini already), and hands it to the running session, which changes this player's delay before its next frame's local input (`Gprb::Session::SetInputDelay`, `Machine::SetInputDelay`); every later game of the session (an Other Games session: every epoch) plays with it. A profile is picked again from the game's round trip (each player plays their own: docs/gameplay-rollback-status.md, "Delay profiles"); an Other Games room picks it from the round trip at that moment. It is not busy-gated and needs no answer: `game-status.json`'s `inputDelay` shows it taken. A higher delay repeats the player's last input for the frames it adds; a lower one drops the player's next inputs for the frames it takes away (those frames went out already). Every machine gets the same inputs either way, and only the player's own inputs are delayed, so the others need not know: nothing is sent to them, and nothing restarts. A Dolphin that has not booted a game yet (Configure) takes the file at its first boot; the launcher removes it before each start, and it no longer reads Input Delay back from Dolphin.ini when Dolphin closes (only the launcher sets it).

`offlineDelay` (2026-12-07, card 1295: a delay on every offline controller read, so practice feels like online play) is the offline input delay's frames, 0-9: Dolphin keeps it (`[Online] OfflineInputDelay`) and, while nothing online runs, gives every read of this PC's controllers the controller as it was that many frames (video fields of emulated time) before (the read made nearest that long before, not the newest at or before it: a read's time is a little after its SI poll by however late the poll's event ran, and "at or before" skipped a frame's read and gave the one before it twice now and then, bug report #638): GameCube controllers in `Gprb::ReadHostPad` (a mapped controller, the adapter, an engine's own reads), emulated Wii Remotes in Dolphin's Bluetooth. "Online" is a network session's frames, a search or a connected match, an online CSS or a room (the screen the plugin reports), an Other Games session or Dolphin's netplay; there the online delay counts. The file may carry `offlineDelay` alone: the launcher sends it so when only the offline delay changed (the switch, or on Automatic a new online game's delay), so a game running online is not handed its delay again. A Dolphin from before `offlineDelay` ignores such a file (no `inputDelay`) and the key. The launcher's frames: common/input_delay.ts `offlineDelayFrames`.

### What Dolphin and the game must do (next phase)

1. **Watch for `join-room.json`.** Keep polling the online folder (every 500 ms, as `User.cpp`'s watcher does for `user.json`, but without stopping once logged in). On a new file: read it, delete it, ignore it if `version` is not 1, the code is not 4 of the 20 letters, or `createdAt` is more than 3 minutes old (a request from a start that never got that far).
2. **At start-up**, read a request that is already there (Play wrote it before Dolphin started), answer it `accepted` and keep it until the game reaches the main menu (the boot is never busy; `game-status.json` says idle meanwhile); then go straight to the room's CSS, skipping the menus, and join (`room-join`). The 3-minute window covers the SD card copy and the boot.
3. **While running:** busy → answer `refused` and change nothing in the game (`docs/design/rooms.md` #20). Idle → answer `accepted` and go to the room: from the menus or an idle online CSS straight to the room CSS; from another room, leave it first (`room-leave`). If the join then fails, show the server's text on the room CSS's status line, as for a code typed on the keypad.
4. **Write `game-status.json`** on every state change and every 5 s, atomically, with `lastRequest` set to the answer for the request's `id`.
5. **The online connection**: open it (`hello`) when `user.json` is read and the game is logged in, keep it while the game runs (reconnect with backoff if it drops), close it on logout or exit. It carries the room's requests and pushed state; it is what counts the player as online.
6. **The room's game ticket** (section 3): on `room-start`, the mode-3 ticket from the P2P port while the online connection stays open; `room-back` after the game.
7. Report each room game as it ends to `/v1/ranked/report-game` (match history): `winner` the winner's uid (a team battle: the winning team's lowest slot), and in `players` every player of the game with `port` and `place` (1 = first, shared by a tie and by a team; a 1v1's winner 1 and loser 2, both 1 after a draw) and `team` in a team battle, or `{uid, port, left: true}` for one who left (`Online/Ranked.cpp`).

## 6. mmclient

```
mmclient online --user-json a.json [--hold-secs 60]
mmclient room --user-json a.json --create [--private] [--open 3,4] [--close 2] [--teams] [--team N]
              [--ready [--character N --costume N]] [--play [--back-after-secs S | --quit-after-match]] [--hold-secs S]
mmclient room --user-json b.json --join KFQB [the same options]
```

Both keep an online connection open like a running game and print every message from mm as one JSON line. `--play` sends the room's game ticket from a new port when the room starts and prints `{"type": "mmclient-ticket", "result": …}` (the same result as `mmclient search`). Without `--back-after-secs` the player stays "in game", which keeps the room in game in the list; `--quit-after-match` drops the connection right after the match is made, like a game that closes mid-match (its slot becomes open and empty). Exit codes: 0 done or left, 2 `hello` refused, 3 create or join refused, 1 other.
