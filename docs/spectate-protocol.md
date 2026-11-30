# Spectating: protocol

_2026-10-13. The design and the user's decisions are in `docs/design/spectating.md`. Server: `server/crates/common/src/spectate.rs` (types and chunk checks, shared with `mmclient`), `server/crates/mm/src/live.rs` (uploads, roles, the live store), `server/crates/accounts/src/live.rs` (the launcher's API and spectator chat)._

Three legs:

1. **Upload:** a player's game → mm, on the online connection (`docs/rooms-protocol.md` §2).
2. **Relay:** mm → accounts, on mm's loopback listener. Launchers never reach mm over HTTP.
3. **Watch:** accounts → the spectator's launcher (`/v1/live*`, session auth).

And for a room's own members (2026-10-19): mm → the game of a member who is not in the room's game, on that game's online connection (channel 2, `docs/rooms-protocol.md` §2 "Watching the room's game"): the same kept chunks, played in that member's own Dolphin from the room CSS (`docs/design/rooms.md` §1.3). It reads only what mm keeps for spectators; the players' games do nothing more for it.

Replay chunks travel exactly as `.brep` stores them (`ReplayFile.h`): a 20-byte header (FourCC, flags, stored length, raw length, CRC-32 of the stored bytes), then the stored bytes. Only `INFO`, `SETP`, `SYNC`, `FRMS`, `EVNT` and `ENDG` are sent, never `FTSP` or `FTRM`.

## 1. Upload (game ↔ mm)

JSON goes on channel 0, like every other online message (at most 8 KiB). Chunk data goes on **channel 1** (binary, reliable). An error is answered with `spectate-error` and the connection stays:

```json
{"type": "spectate-error", "op": "spectate-offer", "error": "…"}
```

### `spectate-offer` (game → mm)

Sent at the barrier of every game when the player's "Show my games on the Spectate tab" is on (Dolphin.ini `[Online] StreamGames`, default true; "Let others stream my games" before 2026-10-21). A player with it off sends nothing at all for spectating, except in Ranked: a Ranked set's games are always offered and streamed, as the server's record of the set (2026-10-21, §1.1).

```json
{"type": "spectate-offer", "matchId": "mode.direct-…", "gameUid": "<32 hex>", "game": 2,
 "paused": 0, "rollbacks": 1.4, "listed": true}
```

| Field | Meaning |
|---|---|
| `matchId` | the match mm made: a `get-ticket-resp`'s, or a room game's start |
| `gameUid` | the replay's `game_uid` (`replays.md` §4.4), the same on every player's game (builds up to 0.1.72 put their own count of a room's games into it, so a room game's players could send different ids; see below) |
| `game` | the game number the players see (INFO `gameIndex`), 1-99 |
| `paused` | how many times this player's uploader paused in its last game (0 for the first game) |
| `rollbacks` | its last game's average rollback depth in frames (0 for the first game) |
| `listed` | the player's `StreamGames`: whether spectators may see the stream. Left out by older builds (which offer only when it is on): true |

mm accepts an offer only:
- from an online connection whose account plays in that match;
- for a match mm made in the last 6 hours;
- for at most 64 games per match.

mm keeps its matches in memory, and reads the last 6 hours of them back from `mm_matches` when it starts (2026-10-22, bug report #80: after a restart, every deploy, each offer of a set under way was refused "That match isn't yours to stream"). The game offers its game under way again once its connection is back, and that offer starts a new stream for the match: the stream's score so far is not known, and its earlier games are not in it. A game that already ended is not offered again (its `spectate-end` is queued already): until 2026-11-01 it was, and a restarted mm listed every open game's last game again, hours over, as a new stream that played back and then waited "Next game soon".

A second offer for the same game from the same account replaces the first. An offer whose `gameUid` mm doesn't know, from a player who hasn't offered for the match's open game, is for that game: the players of a match play its games together, one at a time. Each player's roles name the `gameUid` its own game sent. (Production 2026-10-14, room TLSZ: an older host's game offered its room game as game 4 and the guest's as game 1, under different ids; mm made two games with a primary each and no witness, and refused one upload.) An offer for a new game of the match closes the match's open game, if any (its upload stopped before ENDG): what was kept stays, and spectators get `bad` "The rest of this game wasn't streamed." for it.

### `spectate-role` (mm → game)

```json
{"type": "spectate-role", "gameUid": "<32 hex>", "role": "primary", "slot": 17, "from": null,
 "headers": true, "rate": 2048}
```

mm decides once every player of the match has offered, or 2 s after the first offer. The **primary** is the player with the fewest `paused`, then the lowest `rollbacks`, then the host. Every other offering player is a **witness**.

| Field | Meaning |
|---|---|
| `role` | `primary`: send the chunks. `witness`: send digests. `none`: send nothing more for this game (spectating off on the server, or the offer came too late). |
| `slot` | mm's number for this upload, used in data packets and digests |
| `from` | `primary` only: the first `FRMS` frame to send (`null`: from the start) |
| `headers` | `primary` only: send `INFO`, `SETP` and `SYNC` first. They're false when mm already has them (a takeover). |
| `rate` | the pacer's rate in bytes per second |
| `startRate` | optional: the pacer's rate during the game's first 10 s of running (bytes per second, at most `rate`; 0: nothing then). Without it the game's own (1,536). |

A takeover is a new `spectate-role` to a witness, with `role: primary` and `from` set.

mm's `MM_SPECTATE` setting, the kill switch, decides what offers get:
- `off` (the default): every offer gets `none`.
- `witness`: everyone is a witness, so only digests flow and nothing is listed.
- `on`: the roles above.

### Data (game → mm, channel 1)

```
u32 slot | u32 seq | u32 offset | u32 total | bytes
```

These are little-endian. Dolphin (`Online/Spectate.cpp`) sends packets of at most 512 bytes, at the role's `rate` with a 1 s burst (`startRate` during the game's first 10 s of running; the headers usually go before, in the countdown), and nothing more while 2 KB to mm are unacknowledged. `seq` counts the slot's chunks from 0, and `total` is the chunk's whole size including its header (at most 64 KiB + 20). A chunk may come in several packets: `offset` is where these bytes start, the packets of one chunk come in order, and the next chunk starts after the last one (`offset + len = total`). Packets are at most 1,200 bytes.

mm checks every chunk. A failure ends the slot (`role: none`) and, when a witness exists, a takeover starts:
- **Header:** the type is one of the six; the flags are only deflate and critical; the stored length matches; the CRC-32 matches.
- **Size:** the raw length is within the type's limit (`ReplayFile.h` `MAX_*`).
- **Order:** `INFO`, `SETP` and `SYNC` come first, once each. `FRMS` are contiguous: the first one's `first_frame` is anything, then each starts at the previous `first_frame + count`. A takeover's first `FRMS` starts exactly at `from`. `ENDG` comes last.
- **`FRMS` content:** it inflates (zlib) to exactly its raw length, and that length fits its own `count` and ports.
- **`INFO`:** JSON whose `matchId` is the offer's and whose players' `uid`s are all players of the match.
- **Budget:** 2 MB per game. The rate is a token bucket of 4 KB/s with a 64 KB burst (the headers come at once).

### `spectate-digest` (witness → mm)

```json
{"type": "spectate-digest", "slot": 18, "frms": [[1080, "9c0f…(16 hex)"], [1140, "…"]]}
```

Each entry is an `FRMS` chunk's `first_frame` and the first 8 bytes of SHA-256 over its **raw** (inflated) bytes. There are at most 30 entries per message, sent every 5 s.

mm compares each entry with the primary's chunk of the same `first_frame`. An entry for a chunk mm doesn't have yet waits, up to 120 entries. If any differ, the game is marked bad: spectators get `bad`, and mm logs both accounts.

### `spectate-pause`, `spectate-resume`, `spectate-stop` (primary → mm)

```json
{"type": "spectate-pause", "slot": 17, "reason": "rtt"}
```

`reason` is `frame`, `timesync`, `rollback`, `rtt`, `loss` or `queue` (`design/spectating.md` §4.3).

- **Pause:** mm moves the upload to a witness, or to a standby that resumed, at once if it has one. The paused player becomes a standby and sends nothing. With nobody to take over, the paused primary keeps its role (held) and resumes by itself.
- **Resume:** a primary that kept its role just goes on. A standby sends `spectate-resume` too, with the slot it had, once it has had the same 10 s without a signal (2026-10-25). If the game's primary is held, or the game has none, the standby takes the game over at once and the held primary becomes the standby; otherwise it stays standby until a takeover. (Bug report #145: a room's 1v1 whose primary paused went to the witness, which paused 50 ms later. Standbys never sent a resume, so the watchers waited 40 s for that witness to resume by itself, and its next pause froze them again.)
- **Stop:** the player sends nothing more for this game. If nobody else can take the upload over (no witness, no standby that resumed), mm cuts the game: spectators get `bad` "The rest of this game wasn't streamed." (they play what came). With a standby that hasn't resumed yet, mm first waits for it, up to 45 s (spectators see "Buffering…"): it takes the game over from the next frame mm needs when it resumes, and the game is cut once the wait runs out, its game ends (`spectate-end`: a standby resumes only during its game) or it leaves. (Bug report #291, 2026-11-14: 470 of the day's 865 cut games were cut at once while the other player's upload was only paused; standbys resume 12 s after their takeover at the median, 37 s at the 95th percentile.) The players are still playing it: the row stays playing and the wait between games starts only at the game's end (`spectate-end`). The same holds when the last uploader leaves or sends a bad chunk; a pause is not cut (it comes back within seconds).

mm also starts a takeover when the primary has sent no chunk for 5 s while a witness's digests show the game ahead of what mm has. A primary with no `FRMS` yet is given the uploader's start hold too: the witness must be past frame 900 (the game's first 10 s, when nothing was sent before 2026-10-19 and now only a trickle that a queue on the uplink holds, and 5 s more). The stalled player gets a new `witness` role, so it stays a backup that a later takeover can hand the game back to. With nobody to take over, the primary keeps the game, and only after 30 s without a chunk is the game cut. (Production 2026-10-14: the headers' arrival didn't count as progress, so 435 of 572 games were taken from their primary 12-14 s in, as its headers landed, and the stalled player was dropped as a backup; a pause of the new primary then left the stream with no data for 10 s or more, and a stall cut the game.)

### `spectate-end` (every player's game → mm)

```json
{"type": "spectate-end", "matchId": "mode.ranked-…", "gameUid": "<32 hex>", "endMethod": "game",
 "winnerPort": 2, "isTeams": false, "players": [{"port": 1, "uid": "…"}, {"port": 2, "uid": "…", "teamId": 0}],
 "setGame": 2}
```

`perf` (2026-10-22; left out by older builds and by games not played over the network): this PC's speed over the game, from its `ENDG`: `{"frames": 7020, "fps": 59.94, "ownLate": 0.01, "followed": 0, "peerFps": 44.5, "slow": false, "peerSlow": false}` (`peerFps` only when `followed` is above 0). `ownLate` is the share of frames late without a rollback before them (this PC's own speed), `followed` the share run at the speed of a peer that could not keep up, `slow` / `peerSlow` whether the game showed "can't keep up" for this PC / a peer. Builds from 2026-10-22 (later the same day) add the game's input delay and what it cost on this screen: `"delay": 2, "delayProfile": "normal", "delayAsked": "normal", "delayFixed": false, "rttStart": 117.2, "ping": 121.5, "jitter": 6.1, "rollbacks": 0.41, "depth": 1.55, "rollbackMs": 6.3, "lateAfterRollback": 0.08, "hitches": 0.071, "waits": 0, "waitMs": 0, "resimMs": 3.92` (the profile played; `delayAsked` was the one asked while the players agreed on a profile, the same since each plays their own; ms; shares of frames, `hitches` of presents; `common::speed::GameDelay`); fields that do not read as valid are left out and the rest counts. mm records it for the match's players (`speed_reports`, `docs/design/speed-check.md`); one that does not read as valid is dropped and the report counts without it.

`setGame` (Ranked only, 1-99; left out by older builds and in other modes): the set's game as the player's result report numbers it (`gameIndex`: a desynced game played again keeps its number, unlike `game`). With it, mm records the game's result as this player's game says it (§1.1).

A `none` role after a `primary` or `witness` one (a paused primary that mm handed on as a standby) does not stop it: that game's end is reported too (2026-10-22: before, a Ranked game whose upload paused for the PC's speed lost that player's result in `ranked_game_results`). Only a game mm answered `none` from the start (spectating off) sends none.

How a game the player offered ended, from its own `ENDG` (`winnerPort` and `quitterPort` 1-4, left out for a draw or none; `players` from its `INFO`). Every player's game sends it once per game, whatever its role and however its upload went (not when mm answered `none` from the start, below): an upload cut before its `ENDG` used to leave the game out of the list's score (production 2026-10-15, a Ranked set listed as "Game 3 · 1-0"). mm counts each game's result once: from the upload's `ENDG` when that comes; a report that arrives while the upload still goes on waits for it (the score doesn't run ahead of what spectators have seen), and counts when the upload is cut or the match's next game is offered. The winner's uid comes from the kept `INFO` if there is one, else from the report, players of the match only. Reports from strangers are refused; reports for a game mm doesn't know (spectating off) are ignored.

### 1.1 Ranked: streamed for the record (2026-10-21)

A Ranked set's games are always streamed, whatever `MM_SPECTATE` and the players' `StreamGames` say: both games offer every game (`listed` says whether the player lets others watch), mm gives one the primary and the other the witness as usual, and every player's game sends `spectate-end` with `setGame`. `MM_RANKED_STREAM=off` puts Ranked back under `MM_SPECTATE`. Such a stream is listed and served to spectators only under `MM_SPECTATE=on` and once a player of it offered with `listed` true; otherwise mm keeps it (the witness's digests are still checked against it) but `/status`'s `live` and `GET /live/{stream}` leave it out.

It is what accounts checks a game only one player reported against (`common::ranked::resolve`). mm writes to the database:
- `ranked_presence (match_id, uid, online, stalled_since, changed_at)`: whether each player's game has an online connection to mm, when the set is made and whenever that player's first connection opens or last one closes, for 3 hours after the set was made. `stalled_since` (migration 0021, bug report #105): the game stopped running while connected (no `game-alive` for 30 s, `docs/rooms-protocol.md` §2), since its last `game-alive`; NULL while it runs, set again to NULL when it runs again, and kept when a stopped game's connection then closes. A newer `changed_at` wins. When mm starts, it records the sets it reads back again: offline for each player whose game is not online yet, then online when it is (a stall from before the restart is not known again until it lasts 30 s more).
- `ranked_game_results (match_id, game_index, uid, winner, end_method)`: each player's `spectate-end` for a Ranked game with `setGame`, ended by `game` or `quit` (a Ranked quit loses the game for the quitter); a desync, a disconnect and the like are no result. `winner` is null for a draw.

A game only one player reported counts at once when the other player's game told mm the same winner, and voids the set as `ERROR` when it told mm another. Without that, it counts after the grace period (2 minutes) only when the other player's game is not connected to mm (or mm recorded nothing, as for sets from before this); while it is connected, the report waits, and the set is `ORPHANED` after 30 minutes. An `opponent_left` about a player whose game is still connected and running blames nobody. A player whose game had already **stopped running** when the report was made (`stalled_since` at or before the report: frozen, its connection still up) counts as gone, at once: their lone report's game counts without the grace period, and an `opponent_left` about them abandons the set for them at the next sweep (30 s). A game that stopped only after the report is still taken as running then (the report may be untrue), and one that runs again is no longer stopped. Bug report #105 (2026-10-22): the frozen opponent's set waited 19 minutes for its window to close, and would have been `ORPHANED` at 30.

### 1.2 Other Games rooms: machine streams (2026-11-30)

An Other Games room's whole-machine session streams the same way (`docs/design/machine-spectating.md`):

- The room's `mods-state` names its stream: `"stream": "mods.<CODE>.<serial>"`. That is the `matchId` its members' games offer under. mm keeps a match for it whose players are the room's members as they come and go (a member who left stays one), mode `mods`.
- The session is one game for as long as it runs (every player's offer has the same `gameUid`, the first 16 bytes of SHA-256 of the match id). The room's host is the primary as soon as it offers: its stream starts at the session's boot. Members who joined later are witnesses.
- Its chunks are `MHDR` (JSON: `kind` `"machine"`, `matchId`, `gameId`, `build`, `boundary`, `rtc`, `startFrame`, `codes`, `boot`, `sd`: the session SD card's root, a spectator's card must match it), `MBOT` (the saves and boot input the session booted with, `boot` bytes in all in parts of at most 64 KiB, stored as is; headers, so a takeover skips them, and mm takes them only between `MHDR` and the first `MFRM`), `MFRM` (up to 60 frames aligned to multiples of 60: `u32 first_frame, u16 count, u8 1, u8 0`, then per frame `u32 checksum, u8 flags, u8 move` and four 48-byte inputs) and `MEND` (JSON, the session's end). mm takes them only in a `mods` match, and P+ chunks never there. `MFRM`s are checked like `FRMS` (contiguous, a takeover's first at `from`), and witnesses' digests are of `MFRM`s. The budget is 64 MB a stream.
- Listed with mode `mods`, `room` the room's code, and the members as `players` (character 0). `GET /v1/live` leaves them out unless asked with `?machine=1`.

## 2. Relay (mm → accounts, loopback)

On mm's status listener (`MM_STATUS_LISTEN`):

- `GET /status`: as before, plus `live`, the list of streams (the `/v1/live` entries without `spectators`).
- `GET /live/{stream}?game=<n>&chunk=<i>`: newline-delimited JSON, from game `n`'s chunk `i` on (default: everything). Each line is one of:

| Line | Meaning |
|---|---|
| `{"t":"game","game":2,"number":2,"uid":"<32 hex>"}` | the stream's 2nd game starts (`number`: the game number the players saw; a desync restart repeats it. A room's games are numbered by mm, 1, 2, 3… in the stream, since each player's game counts a room's games its own way); its chunks follow. `game` in every line is this place in the stream. |
| `{"t":"chunk","game":2,"i":5,"b":"<base64 chunk>"}` | the chunk as uploaded, header included |
| `{"t":"end","game":2}` | the game's `ENDG` arrived |
| `{"t":"bad","game":2,"error":"…"}` | the game can't be shown; nothing more of it comes |
| `{"t":"over"}` | the stream is over; the body ends |

An empty line is sent every 15 s, so idle connections stay open.

A **stream** is a match: a Direct, Unranked or Ranked set, or a room's games while the same players play in the same room. Its id is 12 lowercase hex characters. A stream is over:
- at once when its set can't go on: a game ended by a disconnect, a player leaving the match or an error (ENDG `endMethod` `disconnect`, `stopped`, `error`), or a Ranked player's second win (a Ranked quit is a lost game, the quitter's opponent's win, not the set's end);
- when one of its players leaves the match or the room, once no game of it is going on: mm sees them leave the match's (or room's) chat group, which Dolphin does when the game leaves the online CSS, a new search, another room or a dropped connection (`docs/chat-protocol.md` §2). Between games on the CSS the players stay in it;
- otherwise 120 s after its last game ended (its `ENDG` or a player's `spectate-end`) with no new offer (players without in-game chat never join a group; Unranked, Direct and rooms have no set length). A game going on holds the stream, whether anything of it was uploaded or not;
- when nothing of it (an upload, an offer, a report) has come for 10 minutes.

A match's game after its stream ended starts a new stream that keeps the match's score and game count.

It stays readable for 10 minutes after that.

## 3. Watch (launcher ↔ accounts)

Every endpoint needs a session (`Authorization: Bearer`).

### `GET /v1/live`

```json
{"games": [{
  "id": "3fa9c0d1e2b4", "mode": "ranked", "room": null, "isTeams": false,
  "startedAt": "2026-10-13T18:03:12.345Z", "spectators": 4,
  "game": {"number": 2, "place": 2, "startedAt": "…", "stageId": 3, "state": "playing"},
  "players": [{"uid": "…", "displayName": "Drsmsh", "connectCode": "DRS#1",
               "characterId": 17, "costume": 0, "teamId": null, "wins": 1, "rating": 1523.4,
               "rank": {"tier": "emerald", "division": 3}}]
}]}
```

- The order is newest first (`startedAt`).
- `place` is the current game's place in the stream (the `game` of §2's lines). A launcher joining a set mid-way watches from `?game=<place>` (`place + 1` between games), so it starts with the game being played.
- `state` is `playing`, `between` (waiting for the set's next game) or `over`.
- `rating` is the player's Ranked rating once placed, read by accounts for each answer (mm's entries don't have it); a player still placing, or one who never played Ranked, has no `rating` key. The launcher only sorts by it and doesn't show it (the user, 2026-10-24). If the ratings can't be read, the list goes out without them.
- `rank` (2026-11-14) is the player's Ranked rank, the leaderboard's `{tier, division}` (the emblem beside their name); `null` while placing or never ranked. Read with `rating`; absent when the ratings can't be read.
- A game marked bad is listed with `state: "over"`.
- The answer comes from a snapshot about a second old (mm refreshes it every 0.5 s and accounts keeps it for 1 s). It's limited like `/v1/rooms`.

### `GET /v1/live/{id}/watch?game=<n>&chunk=<i>`

The answer is server-sent events, one JSON object per `data:` line, with a `: ping` every 15 s and `X-Accel-Buffering: no`. A launcher that hears nothing for 45 s reconnects, from the chunk after its newest.

- **403** `playing` "You're playing in this game.": the account plays in the stream.
- **404** `not_found` "This game has ended.": the stream is unknown or gone.

| Event | Fields |
|---|---|
| `welcome` | `stream` (its `/v1/live` entry), `you` (uid), `chat` (the last 20 lines), `spectators` (who watches, this spectator included: `[{uid, displayName, connectCode}]`, each account once in the order they came, at most 100) |
| `game`, `chunk`, `end`, `bad`, `over` | as in §2 |
| `chat` | `line`: `{id, uid, displayName, connectCode, text, at}` |
| `spectators` | `count`, and `names` (as `welcome`'s `spectators`) only when those first 100 changed; every 5 s at most, when the count or who watches changed. (With a crowd, the first 100 who came seldom change while the rest come and go: every spectator getting 100 names every 5 s would be most of the stream's traffic.) |

### `POST /v1/live/{id}/chat`

The body is `{"text": "…"}`, and the answer is 200 with `{"line": {...}}`: the line as the watch streams get it (its `id` too), so the sender's launcher shows it without waiting for its own copy. (Before 2026-11-15 the answer was 204.) The sender must have a watch stream of that stream open.

| Status | `error` | When |
|---|---|---|
| 400 | `invalid` | the text is empty after cleaning, or the body is malformed |
| 403 | `not_watching` | no watch stream open |
| 429 | `too_fast` "You're sending messages too fast." | 5 in 5 s or 30 a minute per account, or slow mode (one line per 3 s above 50 spectators, per 10 s above 200) |
| 429 | `busy` "Chat is busy. Try again in a moment." | the stream already delivered 5 lines in the last second |

The text goes through `common::chat::clean_text` (100 code points, 300 bytes). Names come from the account.

### `GET /v1/live/{id}/spectators?after=<next>&limit=<n>`

Who watches, a page at a time, for the chat's Spectators window (§4.1): `{"count", "spectators": [{uid, displayName, connectCode}], "next": "<after>" | null}`, in the order they came, each account once, `limit` 100 by default and at most 200. `next` is where the next page starts (`null`: that was the last); a page goes on after the last one's end even when others left meanwhile. Only a spectator of the stream may ask (403 `not_watching`); 30 pages in 10 s and 200 in 10 minutes per account (429).

### `POST /v1/live/{id}/report`

The body is `{"line": <id>, "reason": "…"}`, and the answer is 204. accounts stores the reported line and up to 20 lines before it from its own copy in `chat_reports`, with group `spectate-<id>`, `verified` = the number of lines, and `sig` empty. The limit is 5 an hour per account.

Spectator chat lives only in accounts' memory: the last 200 lines per stream, dropped with the stream. **It is never sent to a game's online connection**, so players never see it.

## 4. Playback (launcher ↔ the playback Dolphin)

The launcher (`launcher/src/spectate/spectate_client.ts`) writes each game of the watched stream to `<playback User folder>/Spectate/<stream>/<place>.brep` as it comes: the 32-byte `.brep` header with the game's `uid`, every chunk exactly as relayed, and at `end` the trailer, which makes it a whole replay (`live_game_file.ts`). `Spectate/` is cleared at every launcher start.

The playback Dolphin follows those files through Slippi's comm file (`-i`, `Rollback/ReplayPlayback.h`) in `mirror` mode:

```json
{"mode": "mirror", "commandId": "spectate-3fa9c0d1e2b4-…",
 "queue": [{"path": "…/1.brep", "cut": true}, {"path": "…/2.brep"}],
 "streamOver": false, "closeOnEnd": true, "banner": "Waiting for the next live game..."}
```

| Field | Meaning |
|---|---|
| `queue` | the stream's games so far. Under the same `commandId` games are only added at the end (a set's next game); a new `commandId` is another stream. |
| `cut` | the stream said `bad` for the game, or ended before it did: the file won't grow. Playback plays what is there ("The rest of this game wasn't streamed.") and goes on. |
| `streamOver` | `over` came: no more games. |
| `closeOnEnd` | "Close Dolphin after a spectated game ends" and not Auto play: at the end, a 5 s countdown, then status `close`, and the launcher closes Dolphin. Any replay key cancels it. |
| `banner` | shown at the end of a stream that is over (Auto play: "Waiting for the next live game..."). |

Dolphin re-reads a game's file when its size changes (every 200 ms) and adds the new frames to the playing match (`Gprb::Session::ExtendPlayback`). It arms a game once its setup is there: the match loads, and the barrier before its countdown waits for the first frames. A game it is there for from about its start (the request's first game with at most 20 s received at that barrier, and every next game of the stream) plays from its first frame at normal speed, as far behind the players as the stream comes (about 4-5 s: the frames come about a second after the players' GO, and the countdown runs while more come). A game joined well under way first catches up to the live edge (the newest frame less 3 s) unpresented but for one frame in 15; so does Go Live at any time. At the live edge it keeps 2-4 s of frames by nudging its speed 2 %. It holds ("Buffering…") when the frames run out. While a game has no frames yet it shows "Game found, waiting for data...", and after 15 s that the stream pauses while the players' connection is busy. A game cut before any frames came is passed over: the next game when it comes ("This game wasn't streamed. Waiting for the next game..." meanwhile, state `between`), or, with the stream over, the end as after a game that played (state `ended`, then `close` 5 s later with `closeOnEnd`). A finished game is followed by the next one in the queue; with none yet, it holds its last frame ("The next game starts soon"). Its status file adds `mirror`, `at_end`, `live_edge`, `buffering`, `catching_up`, `catch_rate`, `complete` and `closeIn`, and the states `between` and `close`.

### 4.1 Spectator chat (2026-11-15, bug report #299)

The chat of §3 is drawn in the playback Dolphin's chat window (`Online/SpectatorChat.h`, `VideoCommon/OnlineChatUI.cpp`), which has neither an account nor an internet connection, so the launcher (`launcher/src/spectate/spectator_chat.ts`) is its client, over two files next to the comm file:

- **Launcher → Dolphin, `<comm>.chat.json`**, written whole (a temporary file renamed over it) whenever the chat changes. Dolphin re-reads it when its time or size changes (every 200 ms):

```json
{"stream": "3fa9c0d1e2b4", "you": "<uid>", "over": false, "count": 3,
 "spectators": [{"uid": "…", "name": "carol", "code": "CARO#123"}],
 "lines": [{"id": 7, "uid": "…", "name": "carol", "code": "CARO#123", "text": "nice"},
           {"id": 8, "notice": "Chat is busy. Try again in a moment."}],
 "hidden": ["<uid>"], "done": {"run": "9f2c…", "seq": 4}}
```

| Field | Meaning |
|---|---|
| `stream` | the stream watched. No file, or no `stream`: no spectator chat (stopped watching, or the launcher's Disable Chat). A new `stream` is a new chat. |
| `over` | the stream ended (`over`, or gone): the lines stay, nothing can be sent ("Watch the game to chat."). |
| `count`, `spectators` | the eye on the window's title bar: how many watch, and who (the tooltip: the first 100). |
| `lines` | the last 100, oldest first. `id`s are the launcher's (increasing over every stream); a `notice` is a line the launcher adds: a send or a report refused (the server's message), or "Reported <name>.". |
| `hidden` | the ignore list, `chat-hidden.json` of the netplay User folder (the one the game and the account share). |
| `done` | the outbox items (below) of Dolphin's run `run` the launcher has taken, up to `seq`. |

- **Launcher → Dolphin, `<comm>.spectators.json`**, the Spectators window (a click on the eye) as far as it was loaded: `{"stream", "count": 10000, "names": [{"uid", "name", "code"}], "more": true}`, at most 20,000 names. Written before the chat file's `done` for the page; removed when the stream changes or watching stops. Dolphin reads it only while the window is open, and draws only the rows on screen (`ImGuiListClipper`).

- **Dolphin → launcher, the status's `chat`**: `{"run": "<16 hex, one per Dolphin run>", "out": [{"seq": 1, "stream", "send": "<text>"}, {"seq": 2, "stream", "hide": "<uid>", "hidden": true}, {"seq": 3, "stream", "report": <line id>}, {"seq": 4, "stream", "list": "first" | "next"}]}`. `list`: the Spectators window opened (its first page, again each time) or scrolled to the end of what is loaded (the next 200, `GET …/spectators?after=`); one at a time. The launcher reads the status every 250 ms while watching, does each new item in order (`POST …/chat`, the ignore list, `POST …/report` with the line's server id) and writes `done`. An item for another stream than the one watched is dropped. Until then Dolphin shows a line typed as the spectator's own, and an ignore as done; then the file's line (the server's answer) takes its place.

Text is cleaned by Dolphin again before it is drawn, as any chat. Typing is limited in Dolphin as on the server (5 in 5 s, 30 a minute). The players' Dolphins never get any of this: it only ever goes to the playback Dolphin of a spectator, and the players' own chat (end-to-end encrypted) never reaches a spectator.
