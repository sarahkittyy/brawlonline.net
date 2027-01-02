# Spectating

Status (2026-10-14): uploading, the relay, the safety tests (§4.5), the Spectate tab and watching live are built. Spectator chat in Dolphin is built since 2026-11-15 (bug report #299, §6.4). mm's `MM_SPECTATE` stays `off` in production until it is turned on.

What was built, and where it differs from the plan below:
- **Upload and relay** (§3.1, §3.2): as planned, except the watch stream is server-sent events from accounts (which relays mm's loopback `GET /live/{stream}`), not a WebSocket to mm, so no new public listener or nginx location. `docs/spectate-protocol.md` is the wire protocol.
- **Launcher** (`launcher/src/spectate/`, `renderer/pages/home/spectate/`): Home > Spectate lists `/v1/live` every 3 s while open, newest set first, with each side's stock icons, flags (2026-12-01, bug report #407) and names, the stage's picture, and at the right the current game's time ticking every second and the eye with the spectator count over the mode and "Game 2 · 1-0" (Sarah's pick of the #407 mockups: the stage's name went, so the names get the row's width). New rows slide in and pulse once. The player's own games say "Your game" and can't be watched; the watched one says "Watching". Auto play is a switch on the tab (off, remembered on the computer). The header has a player search (name or code, any case) and a sort, Newest or Highest Elo (remembered on the computer; 2026-10-24, §6.1). Settings > Game has "Close Dolphin after a spectated game ends" (on). Not built: the "Most watched" sort, and "Save to Replays" for a watched set.
- **Watching** (§6.2): the launcher writes each game to `<playback User folder>/Spectate/<stream>/<place>.brep` and drives the playback Dolphin with a `mirror` comm file (`docs/spectate-protocol.md` §4). A spectator joining mid-set starts at the game being played (`/v1/live`'s `place`); the set's earlier games aren't downloaded. Dolphin's mirror mode: loads a game's match from its setup and starts its countdown once its first frames come; a game watched from its start (every next game of a set too) plays from its first frame at normal speed about 4-5 s behind the players (2026-10-19; 13 s or more before), and only a game joined more than 20 s in catches up by itself (the user, 2026-10-14, below); catching up shows one frame in 15 with "Catching up to live · 2:14 / 4:05 · about 20 s"; at the live edge it plays 3 s behind (2-4 s by a 2 % speed nudge); "Buffering…" when frames run out, a LIVE / GO LIVE -12 s button and the End hotkey ("Go Live (Spectating)"), fast-forward stopping at the live edge, "The next game starts soon" between games, a set's next game following on, and at the stream's end the close countdown or Auto play.
- **A game whose upload stops** (players first, §4.3: the only uploader paused three times): mm says `bad` at once (2026-10-14; it used to wait for the match's next game), the launcher marks the game `cut`, and playback plays what came ("The rest of this game wasn't streamed.") and goes on with the next game.
- **Auto play** picks the newest game being played, and a game waiting for its set's next game only when none is (2026-10-14). While a picked game's first frames haven't come, Dolphin shows "Game found, waiting for data..." (its stage loaded once the setup came). Found in the harness, where three Dolphins on one PC made the uploader stop for most games.
- **Windows file sharing:** Dolphin's default open (`_tfopen_s`) refuses a file another program is writing, so a growing game file could only be read once its game had ended. `ReplayFile::ReadFile` now opens shared (`SharedAccess::ReadWrite`).
- **A room's own members** (2026-10-19, `rooms.md` §1.3): a member who is not in the room's game (SIT OUT, or joined during it) watches it automatically in their own Dolphin, from the room CSS, with the same chunks on the online connection (channel 2) instead of the launcher's stream; START or B leaves it, the room never waits for a watcher, and "Game ended, press B to return to CSS." shows once the players are done.
- Not built yet: "Lost sync with this game" reports, the launcher coming to the front when Dolphin closes, and the version check's own message for spectating (a different build gets the replay's "recorded with another version" error, without Play anyway).

## 0. What the user asked for (2026-10-13)

- A **Spectate** tab on Home, next to Overview. It lists every live game the way Public Rooms lists rooms. A click watches one.
- Watching uses the playback Dolphin and has replay controls: pause, play, frame steps, ±5 s, seek, slow and fast. A **Go live** button jumps back to the live game.
- Frames a spectator already received stay cached on their computer. Scrubbing back and forth never asks the server again.
- **Players' games must not be affected in any way.** Under bad performance the replay and upload work is the first thing to throttle or stop. This has to be tested and verified before it ships.
- The playback Dolphin plays at the pinned 16:9, like the players' games, so a screen KO can't desync a replay or a spectated game (§7).

Decided by the user later the same day:
- **"Let others stream my games"** is an opt-out in the launcher's settings, on by default. Its description: "Streams inputs to the server for others to spectate you. Very minimal network load." It decides whether **this player's game uploads**. When one player has it on and another off, the game is streamed from the player who has it on. Only a game where every player has it off is not listed (§3.1, §6.3).
- **Ranked is listed** with no extra delay. **Direct is listed** too. Every mode gets the same short client-side buffer and nothing more.
- A spectator who joins **always catches up to live** on their own, with visible progress (§6.2).
- The list is **newest first** by default and refreshes often while the tab is open. It shows who is playing and how long the game has been going (§6.1).
- Clicking another game while watching switches the open playback Dolphin to it. It catches up again, so a switch is slow, which is accepted.
- Between games of a set, including a room's set, the spectator waits on "Game 2 starts soon" and watches the next game.
- At the end, the final few seconds are held, then the playback Dolphin closes. Launcher setting **"Close Dolphin after a spectated game ends"**, on by default.
- An **Auto play** toggle on the Spectate tab, off by default: when a watched stream ends, it starts spectating the newest live game at once (§6.2). It overrides the Close setting.
- The setting's description adds "Your opponent's game may still stream the match." This may be revisited if players push back.
- **Spectator chat:** a chat window shared by everyone watching a game. **Players in that game never see it.** It may be unencrypted, without the lock icon, if end-to-end encryption doesn't scale (§6.4).

## 1. Summary

Spectating is a live replay. The players' games already record every game's confirmed inputs and checksums (`FRMS` chunks, `replays.md` §4.2). Playback rebuilds the match from those inputs and checks every frame against the recorded checksum. For spectating:

1. One player's game sends those chunks to mm over the online connection it already keeps open. Other players who allow streaming send small digests of the same chunks, so mm can check the stream and switch uploaders if one stops.
2. mm keeps each live game's chunks in memory. It serves each spectator the game from frame 1 and then pushes new chunks as they arrive.
3. The spectator's launcher writes the chunks into a local `.brep`. The playback Dolphin follows that file in `mirror` mode (reserved in `replays.md` §6.2). It plays 3 s behind the newest frame so network jitter never shows as stutter.

The server never simulates, decodes or renders anything. A spectator never touches the players' machines.

## 2. Why inputs, not game state

Measured on 17 real `.brep` files from 2026-10-12/13 (Ranked, rooms, 1v1 and 2v2):

| Part of the file | 1v1 | 2v2 | Needed to watch |
|---|---|---|---|
| `FRMS` (pads XOR-delta + per-frame checksums, deflated) | **420-580 B/s** | **600-670 B/s** | yes |
| `INFO` + `SETP` + `SYNC` + `FTSP` (once per game) | 8-10 KB | 8-10 KB | yes (`FTSP` no) |
| `FTRM` (raw fighter memory, for future stats) | 3.5-6.5 KB/s | 12-14 KB/s | **no** |

An 8-minute 1v1 is about 280 KB of `FRMS`. About half of `FRMS` is per-frame checksums: 4 random bytes per frame that don't compress. A spectator stream could send every 10th checksum instead, at about 250 B/s, but this proposal starts with the file's chunks unchanged so one parser serves both.

The alternative, streaming state, has two problems. A playable state is the rollback region set, which is megabytes (whole-machine keyframes in Orca were 26-30 MB, `backend-design.md` §5.1). Raw fighter memory alone can't drive a Dolphin anyway.

## 3. Data path

### 3.1 Uploading (players' games → mm)

- **What:** the `.brep` chunks the replay writer already produces, minus `FTRM` and `FTSP`: `INFO`, `SETP`, `SYNC`, every `FRMS` (one per 60 confirmed frames), `EVNT`, `ENDG`. Nothing new is encoded. The writer already deflated each chunk.
- **Where:** on a new ENet channel of the **online connection** a logged-in game already keeps to mm (UDP 43113, `rooms-protocol.md`: "A running, logged-in game keeps one connection open"). That means no new socket, no TLS handshake and no new login. The connection is serviced by the `Rooms` thread (`Online/Rooms.cpp:1146`), never by the CPU thread.
- **Who:** only players whose "Let others stream my games" is on take part. Their game says so in its ticket. A player with it off sends nothing at all: no chunks and no digests. From those who have it on, mm picks one **primary** per game at the barrier: the player with the most headroom (§4.3), the host on a tie. Every other player with it on is a **witness**. In a 1v1 where only one player has it on, there is no witness, so no takeover and no cross-check. That stream is trusted as sent, and the game ends for spectators if its only uploader stops. A witness sends a 12-byte digest per chunk (`first_frame` plus a hash of the uncompressed pads and checksums), batched every 5 s, about 0.1 kbit/s. It keeps its own copy of the chunks in memory (≤ 0.5 MB per game, kept even with `SaveReplays` off).
- **Takeover:** mm sends `spectate-upload {from_frame}` to a witness when the primary goes quiet for 5 s or says it paused (§4.3). The witness sends from that frame through the same pacer. Spectators show "Buffering…" while the gap fills. A primary that quits a 3-4 player match while the others play on (its `ENDG` or `spectate-end` says `quit-left`) is handed on the same way (2026-12-09, board: a room's watcher was sent back to the CSS when one of three players quit). That `ENDG` is not the game's end: mm drops it, and it drops the short `FRMS` before it too, because its last frames may never have been confirmed. mm holds a short `FRMS` and what follows it until the `ENDG` says how the game ended. A witness that quits is never picked for a takeover.
- **Validation:** if a digest differs from the primary's chunk, mm ends the stream ("This game can't be shown") and logs it. One modified client can't show spectators a fake game. Peers' confirmed inputs are byte-identical; the files' `inputsSha256` already matches.
- **Cost on the primary:** a 500-650 B chunk per second plus ENet/UDP headers ≈ **4.5-5.5 kbit/s up**. That is roughly 10 % on top of the game's own traffic (measured 2026-10-13: about 45-50 kbit/s per player, one datagram a frame; before that day's fix ~160 kbit/s from a joiner and ~740 from a host, `gameplay-rollback-status.md` Phase 26). §4 explains why that still can't hurt the game.

### 3.2 mm (relay)

- **Live store:** each live game holds its chunks in memory, plus the match's earlier games, so a set can be scrubbed. A game stays listed while it plays and for 10 min after its set ends. Nothing is written to disk. A restart of mm loses the streams; it reads the matches of the last 6 h back from the database, so the sets under way stream again from their next offer, each as a new stream (bug report #80).
- **Limits** (uploads are untrusted): a chunk ≤ 64 KB; a game ≤ 2 MB; an uploader ≤ 4 KB/s; frames contiguous. Headers, CRCs and sizes are checked as `ReplayFile` reads them (`replays.md` §8.1).
- **No server delay** (the user, 2026-10-13: not for Ranked either). mm relays each chunk as soon as it is validated. The only delay is the spectator's own buffer (§6.2), about 4-5 s behind the players in all: up to 1 s for a chunk to fill, the network, and the 3 s buffer.
- **Fan-out** runs in a tokio task, off mm's ENet thread. The ENet thread only hands each validated chunk to a `tokio::sync::broadcast`.
- **List:** `GET /v1/live`, served from a 1 s snapshot like `/v1/rooms`. For each stream it gives:
  - mode, ruleset and stage;
  - players (name, code, character, costume);
  - set score and game number;
  - the set's and the current game's start times (UTC), so the client can show elapsed time;
  - the spectator count.

  A game is listed when at least one of its players streams it (§3.1).
- **Watching:** `GET /v1/live/{stream}/ws` (WebSocket). The client sends `{from: <game>, <frame>}`. mm sends everything from there, then each new chunk as it arrives. On reconnect the client asks from its newest frame, so nothing is sent twice. Each spectator downloads each chunk exactly once.
- **nginx:** `location ^~ /v1/live` proxies to a new public axum listener in mm, with `Upgrade` headers for the WebSocket. A push doesn't deploy the nginx site; it is installed by hand on sarahvps2, so it has to go in before the matching server code ships.

### 3.3 Spectator (launcher + playback Dolphin)

- The **launcher** holds the WebSocket and appends the chunks to `<playback user folder>/Spectate/<stream>/<game>.brep`. The playback Dolphin stays as `replays.md` §6.2 has it, with no login and no sockets. It follows the growing file in `mirror` mode, as Slippi's mirror mode follows a growing `.slp`.
- The file **is** the client cache. Seeking back reads it, and so does the keyframe store (`ReplayKeyframes`, every 5 s, 768 MB cap). The server is never asked again.
- A game watched to its end is kept as a replay (§6.1, "Save Spectated Games"). The stream has no `FTRM`, so the spectator's own game makes it: it runs every frame of the match (a joiner's catch-up starts at the first frame too), reads the fighter memory the players' games read, and writes it to `<game>.brep.fighters` (`ReplayRecorder.h` `WatchFighters`, both engines; `.part` until the game's last frame ran; a frame run again after a seek counts once; a game that desynced leaves none). The launcher puts it into the copy it keeps (`replays/src/highlights/fighter_memory.rs`), which then has the chunks a player's own file has (only addresses, object ids and bytes the game never wrote differ), so stats and highlights work as for any replay. A game left before its end, or watched before 2027-01-02, has none, and its stats page says so.

## 4. Players come first

The rule: **no part of spectating may make a player's game worse, and the test suite has to prove it.** Under any pressure, the order in which things give way is:

1. The **uploader** stops sending. Spectators fall behind, or a witness takes over.
2. The **replay writer** falls behind. Its queue grows and the recording is finished later.
3. Never: the CPU thread, the GPU thread, audio, or the P2P rollback traffic.

### 4.1 CPU

- The CPU thread's work is unchanged. It already copies each final frame into the recorder's queue (`ReplayRecorder.h`: "These only copy small records"). The uploader reads chunks the writer has finished, on the `Rooms` thread. The CPU thread never waits for, locks with, or allocates for the uploader.
- **Thread priorities** (also worth doing now, without spectating): the `Replay writer` thread runs at the lowest priority on every OS: `THREAD_PRIORITY_LOWEST` on Windows, `QOS_CLASS_UTILITY` on macOS, `nice 10` on Linux and Deck. When the machine is short of CPU, the OS runs the game's threads first and the writer waits. Today it runs at normal priority.
- **Queue cap:** with `FTRM` a 1v1 frame is ~4.6 KB raw, so a writer that is starved the whole game hits `MAX_QUEUED` (64 MB, `ReplayRecorder.cpp:38`) after about 4 minutes. Then the recording is marked truncated and the game goes on. That's acceptable, but it has to be measured (§4.4 T2) instead of assumed.
- Upload adds no compression and no new thread: one `enet_peer_send` of ready bytes per second.

### 4.2 Network

- **No new connection:** the online connection already exists and is already the heartbeat.
- **Pacer:** a token bucket at 2 KB/s with a 2 KB burst. The uploader also keeps at most 2 KB unacknowledged in ENet. On a congested uplink it fills almost no router queue. A backlog (after a pause or a takeover) goes through the same pacer and is never burst.
- **Small packets:** each chunk goes out as packets of at most 512 B (header included), at most 2 KB/s, and nothing more while 2 KB are unacknowledged. At 256 kbit/s up, a 512 B packet holds the link for 16 ms. (Built 2026-10-13: the pacer runs on the Rooms thread's 10 ms tick; sending right after the session's own input packets is not done.)
- **DSCP CS1** ("background") on the upload's packets where the OS allows it (Linux, macOS). Home routers mostly ignore it, so nothing relies on it.

### 4.3 Backoff (the uploader stops first)

The primary's uploader reads signals the session already has (`Gprb::Session::GetLinkHealth`: counters and averages the CPU thread publishes with relaxed atomics), every 10 ms, on the `Rooms` thread. **Any** of these pauses it at once (as built 2026-10-13, `Online/Spectate.h` `Options`):

| Signal | Pause when |
|---|---|
| Emulation speed (`frame`) | the displayed frames that ran late (over their schedule) in the last 2 s are more than twice the game's normal for 2 s plus 4 (a hitch is let through) |
| Time sync | not used: the session can't tell a wait for another player's input from its routine pacing polls (about 116 updates a second with no frame to run in normal play, measured 2026-10-13); the rollbacks show that trouble |
| Rollbacks (`rollback`) | the ~2 s average rollback depth is over the game's own average for its first 10 s + 1 frame |
| P2P latency (`rtt`) | not used since 2026-12-17 (below): both players' games see the same ping, and what the upload adds to this player's uplink shows in its own round trip to mm (the round-trip yield, §4.5) |
| P2P loss | not measured: GekkoNet reports no loss; lost input packets show as stalls and rollbacks |
| Upload queue (`queue`) | more than 8 KB of upload unacknowledged (from 2 KB on, nothing more is sent) |

- **The start** (the user, 2026-10-19: the 10 s wait at a game's start was jarring for spectators and for room members watching while they sit out): the headers (INFO and SETP, deflated, about 1.7 KB) go at the role's rate in the players' countdown, when the session isn't running yet. During the game's first 10 s of running the uploader trickles at `start_rate` (1,536 B/s, about what a busy 1v1 records; mm's `spectate-role` may send `startRate`, 0 for the old hold), and only the upload queue and the round-trip yield (§4.5) hold it, as the other signals have no normal yet. Then the role's rate (2 KB/s). A spectator's first frames come a second or two after the players' GO instead of 13 s or more (10 s after GO, the countdown before it).
- **The game's normal** is its own first 10 s of running (built 2026-10-13, after the first harness run): nothing but the queue pauses during them (the start of a match has its hitch at GO), and every rule compares with them. A PC that always shows some late frames is not held to a faster PC's normal: on the shared test PC two Dolphins showed about 13% of frames late for a whole game, and a fixed limit kept the upload paused until the game ended.
- **Resume** after 5 s with no signal (a signal looks back 2 s, so about 7 s after the pause; 10 s before 2026-12-17). A paused primary that mm handed on (a standby) tells mm the same way, and takes the game back when the player it went to has paused too (2026-10-25, bug report #145). A player who takes the game over is judged only on what came after: the late frames since it got the game, and the rollbacks and the ping (averages over about 2 s) once it has had the game for 2 s; the queue and the round-trip yield hold it from the start (2026-12-02, bug report #423: both players' games feel the same hitch and the same link, so 1,464 of prod's 8,689 takeovers on 12-01 paused again within half a second on the trouble that paused the upload they took over, and a room's watchers froze for up to 10 s). After the third pause in a game, the primary stops uploading for that game and tells mm, which moves the stream to a witness. A burst of late frames or rollbacks that starts while a player has sent nothing of the game for 2 s (a witness, a standby, a paused primary) takes back one of its pauses, since its upload can't have caused it (2026-12-19, bug report #881). Before, a game with a burst every 15 s or so, felt by both players, paused whoever uploaded on each one. Both players reached their third pause and mm cut the game for its spectators and the room member watching it: that game was cut 106 s in after 6 pauses in 77 s, and prod's mm cut 520 of ~45,000 streamed games that way on 2026-12-19.
- **A pause is a test** (2026-12-17). When the late frames or the rollbacks are still there 4 s after the upload paused (`futile_after`), with nothing of it sent meanwhile, the trouble is not the upload's (the other player's line, the PC, the route). The upload resumes (a standby tells mm it can take the game back), that pause does not count towards the three, and those two signals are let be until they have been gone for 5 s; trouble after that pauses again. The queue and the round-trip yield hold it all the while. The ping no longer pauses at all. Why: a room set (MARI#875 vs MORS#136, 2026-12-17) froze for its watchers for over a minute and then skipped to the next game. Game 3's primary paused for a ping 20 ms over the game's start, the other player's game it went to paused 2 s later for the same ping on the same link, and both stayed paused for the 72 s left of the game. Production that day: of 52,129 streamed games, 4,739 left their watchers with nobody uploading for 3 s or more and 1,627 for 20 s or more, 166 lost their end, and 54% of the takeovers after a ping pause paused again within 3 s. The upload is 0.6-2 KB/s with one 256-byte packet in flight; trouble that stays a minute with it stopped is not its doing.
- **The rest of a game goes out once it is over.** A paused primary still holding its role resumes when its game has ended (ENDG in, the session stopped running) and sends what is left at 4 KB/s (mm's per-game bucket rate) in 1 KB packets, with up to 4 KB unacknowledged: no game is there to protect, and a new game's offer closes an unfinished one (its watchers skip its end). Before, it waited its 10 clean seconds and then went at 2 KB/s, and the game above was closed before its last 72 s arrived.
- **Choosing the primary** (among players who stream, §3.1): each game reports its last game's pauses and its average rollbacks at the barrier. mm picks the player with fewer. A player who paused last game is never chosen while another streaming player can upload.
- When **every** streaming player is paused, spectators see "Buffering — the players' connections are busy" and wait. The game never pays for the stream.
- **Kill switches:** mm's `hello` reply carries `spectateUpload: off | witness | on` and the pacer rate. One server config change turns uploading off for everyone at once, without a launcher update, which matters because a launcher update is slow to reach everyone. A player can also turn it off for themselves ("Let others stream my games", §6.3).

### 4.4 Verification before shipping (pass criteria)

These tests are built before the feature (§8 P1). Each runs three ways: **uploader off**, **on**, and **forced**. Forced means backoff disabled, sending at full rate. Forced exists to prove a test can see harm at all. A test where forced looks the same as off is too weak and doesn't count.

| Test | Setup | Pass |
|---|---|---|
| **T1 Shared uplink** | Extend `netsim` so a player's P2P traffic **and** its traffic to the (mock) mm share one uplink queue, modelling a home connection. Uplinks of 24, 32, 48, 64 and 128 kbit/s, with `queue_ms` 250 (bufferbloat), plus the `bad_wifi` profile. Identical scripted sessions (`gprb_session.py`), 10 runs per setting. | "on" equals "off" within noise at every cap: rollbacks/s, max rollback, time-sync stalls, P2P RTT p50/p99, frame time p99, desyncs. "Forced" is measurably worse at the low caps. Also record the cap at which "off" itself fails: that's the cusp. |
| **T2 CPU starvation** | CPU burners as in `gprb_replay_stress.py --burn`, raised step by step until "off" drops below full speed. | "On" equals "off" at every step: emulation speed, frame time p99, rollbacks. Also measure how far the writer's queue grows, and when it truncates. |
| **T3 Misbehaving server** | A mock mm that never answers uploads, accepts but never acknowledges, answers at 100 B/s, disconnects mid-game, or sends malformed `spectate-*` messages. | Game metrics equal "off". An instrumented CPU thread never spends more than 50 µs in recorder or uploader calls in any frame. |
| **T4 Platforms** | T1 and T2 on Windows, the Mac test machine (arm64, QoS classes) and Linux/Deck (WSL repro). | Same as above |
| **T5 Staging** | `tools/staging/staging.py`, a real home network with a throttled uplink (a router cap or `clumsy`), a session of manual play | No felt difference; uploader logs show backoffs firing |
| **T6 Prod rollout** | `spectateUpload: off` by default. Then `witness` for everyone, then `on` for an allowlist. | Allowlisted players' per-game rollbacks, max rollback and desyncs (already in `ENDG` and the game report) don't rise against their own games before. Each game's report adds upload bytes, paused seconds, and pauses by reason. |

### 4.5 Results (2026-10-13)

`harness/tests/test_spectate_safety.py` (results in `run/artifacts/spectate-safety/`). The streamer's game packets and its upload to mm share one capped queue (netsim `SharedUplink`, 250 ms of buffer); each game packet records the upload bytes queued ahead of it (ENet channel 1 only: the online connection's own traffic is not blamed), so the upload's cost is exact whatever the game's own traffic does.

What the runs changed in the uploader:
- **The game's traffic is far more than assumed:** the host sends ~750 kbit/s (its 5.5 KB state message every 50 ms; the bandwidth session's local fix brings it to ~45), the joiner ~150. At 1.25x of it the game alone queues ~50-100 ms at its p99, and at about 1x it overflows by itself.
- **No upload during a game's first 10 s.** An upload starting with the match tipped a link 85% full into a queue that never drained. (Replaced 2026-10-19 by a trickle, §4.3 "The start": the game sent 150-750 kbit/s in these runs, before that day's bandwidth fix, and the uploader had neither the yield below nor one packet in flight.)
- **LEDBAT-style yield:** nothing is sent while the round trip to mm (ENet's smoothed `roundTripTime`) is 25 ms over its lowest of the last 10 minutes, menus included. A lowest taken within the game misses a game that fills the link from its first frame; ENet's `lastRoundTripTime` is a 5 s window's lowest and lags.
- **One 256-byte packet in flight**, counted with what is still queued in ENet (`reliableDataInTransit` alone missed it): two in flight cost 1.7 packets' time at the p99 at 260 kbit/s.
- **Late frames are judged against the game's own first 10 s** (a fixed limit paused all game on a busy PC), and stalls are not a signal (routine pacing polls).
- mm: a new game's offer closes an unfinished one (a stopped upload blocked the rest of the set).

Final T1 run (2026-10-13 23:05, Null video backend; the streamer was joiner, 156 kbit/s; passed):

| Uplink | Shipping upload: cost to the game's packets (p99 / max), drops with upload ahead | Forced (no backoff, 16 KB/s) | Flood (16 KB/s junk) |
|---|---|---|---|
| 187 kbit/s (1.2x) | 0 / 12.6 ms, 0 (it held back nearly all the time) | 20 / 212 ms, 31 drops | 210 ms, 10,818 drops |
| 249 kbit/s (1.6x) | 9.4 / 16.9 ms, 0 (one 256 B packet is 9 ms here) | 40 / 157 ms | |
| 467 kbit/s (3x) | 3.6 / 9.0 ms, 0 | 7.7 / 21 ms | |

Earlier runs (two packets in flight) at 160-2,437 kbit/s: the shipping uploader never caused a drop, cost at most 15 ms at p99, and sent nothing at all on links the game itself overflowed. T3 (mm silent, 2 s late, trickling at 1 kbit/s, for a whole game): the game's packets stayed at their 15 ms base, no drops, the online connection dropped and came back.

T2 (2026-10-14 01:45, Null video; passed): two players and a burner on half of the PC's 16 threads, so both games ran late about half the time. The streamer's late frames per second were 31.8 and 40.2 with streaming off, and 35.3 and 30.4 with it on, so on stays within off's spread. Forced was 29.1, in one short game. The uploader read the starvation as its own signal and backed off: it paused once in each "on" game, and in the second one it sent 1 of its 65 chunks. A spectator of a starved game falls behind; the players don't. No checksum mismatch in any game. The first attempt failed before any game: a harness client could not connect to the second Dolphin ("another harness client is already connected"), a one-off harness race that the rerun did not hit.

Reruns after the 2026-12-17 loosening (§4.3 "A pause is a test"), Null video, HEAD 6f5ed5066 with and without the change, the same rig and PC: T1 fails its own pass lines with both builds on today's game traffic (the streamer's game alone sent 58-95 kbit/s from game to game against caps of 70-195 kbit/s). HEAD missed at 1.6x (the upload's max cost 175 ms against 3 packets, 73 ms) and 3x (53 against 40); the change missed at 1.2x and 1.6x (p99 1.6 and 1.7 packets) and 3x (max 112 ms). In every "on" game of both runs the uploader never paused (only the round-trip yield held it, 1-49 s a game), so it ran the same code in both builds: the differences are the games'. No game packet was dropped with upload ahead of it in any "on" game. T2 with the change failed its line on one "on" game (the streamer 9.5 late frames a second against off's 3.7; the other "on" game 2.9), but the other player's game, which uploads nothing, ran as late in every game (474/468, 350/349, forced 666/668, off 115/112 and 175/162): the burner, not the upload. Results: E:\brawl-online-testing\spectate-loosen (t1-fix.json, t1-head.json, safety logs).

## 5. Server capacity (sarahvps2 as it is)

Measured 2026-10-13:

- 6 vCPU (Haswell) and 11.6 GB RAM, 8.8 GB available.
- 17 GB disk free (83 % used).
- Load 0.07. mm is at 3 % CPU and 10 MB RSS. The box also runs a Source game server (`srcds`, 1.5 GB RSS), a TURN server and Docker.
- Outbound over the last 96 days: 201 GB, an average of ~0.2 Mbit/s.
- The NIC reports no link speed (virtual), so **the provider's bandwidth cap is the unknown that matters**. Check the plan before relying on the numbers below.

| Load | Per unit | 1,000 of them |
|---|---|---|
| Live game (ingest from the primary + witness digests) | ~5 kbit/s in; ≤ 0.5 MB RAM including 10 min after the set | 5 Mbit/s in, ~0.5 GB RAM, ~1,000 small ENet packets/s (one core does far more) |
| Live spectator | ~5 kbit/s out; one WebSocket (~50 KB RAM in nginx and mm) | 5 Mbit/s out, ~50 MB RAM |
| Spectator joining mid-game | a one-time burst of the game so far: ~140 KB at 4 min into a 1v1 | 140 MB if all 1,000 join at once (11 s at 100 Mbit/s) |
| Spectator chat at its cap (§6.4) | 5 lines/s per game × ~150 B to every spectator ≈ 6 kbit/s out per spectator | 6 Mbit/s out; at the cap, chat costs about as much as the game stream |

The ballpark: CPU, RAM and disk allow **thousands** of concurrent games, far beyond today's player base. The first limit is outbound bandwidth to spectators, about **5 Mbit/s per 1,000 watching**. A 100 Mbit/s cap is about 15,000 spectators minus what TURN and `srcds` use. The burst to watch for is many people joining one popular game at once. That costs bandwidth, not CPU, and the history chunks are immutable, so nginx could serve them from its cache if it ever matters. Disk only matters if streams are ever kept (Ranked upload); 17 GB holds about 60,000 games' inputs.

## 6. Spectator experience

### 6.1 Launcher: Home > Spectate

- `HOME_TABS` (`pages/home/home_routes.ts`) gets `spectate`; `home_page.tsx:64` gets `{ id: "spectate", label: Messages.spectate() }`.
- The page copies Public Rooms' structure (`public_rooms.tsx`, `public_rooms_view.tsx`). It has the same states (logged out, loading, ready, unreachable) and the same 15 s staleness rule. It polls `/v1/live` **every 3 s, only while the tab is open**. The server answers from its 1 s snapshot, so a new game shows within about 4 s.
- **Rows:**
  - who is playing: each player's stock icon, name and code, with teams shown as rooms show them;
  - **how long the game has been going**: the current game's time, ticking every second in the client from its start time, so it moves between polls;
  - **their ranks** (bug report #1044): the emblem of each player's rank in the game's own ladder (`/v1/live`'s `rank`), nothing while placing or unranked. Every player reads [rank] [character] [flag] [name], from the row's left. The featured game above the list shows no ranks;
  - a mode badge (Ranked, Unranked, Direct, Room), the stage, and "Game 2 · 1-0";
  - **how many are watching: an eye icon with the number next to it** (the user, 2026-10-13), from `/v1/live`'s `spectators`, refreshed with the list. The watch view shows the same eye and number, live from the stream's `spectators` events.
- **Ended streams** (the user, 2026-10-14) stay in the list while the server keeps them (10 minutes): a red ENDED replaces the game time, they sort below every live game, and Watch plays the set from its first game. The server ends a stream as soon as its set can't go on (a disconnect, a player leaving, an error, or a Ranked set won; a Ranked quit only loses that game), not 120 s later.
- **Sort:** newest first by default, by the set's start time. A set's next game doesn't move its row, so the list doesn't reshuffle every few minutes. A new row slides in at the top and pulses once. If the list is scrolled, the scroll position stays anchored to the rows already shown. A sort menu offers "Most watched" (not built).
- **Highest Elo** (2026-10-24; the Elo itself is not shown): the sort menu's other choice, remembered on the computer. A game's Elo is the average of its placed players' ratings (`/v1/live`'s `rating`; a player still placing has none, as on the leaderboard). Highest first, then games without a placed player, ties by the default order; ended streams stay at the bottom. Auto play doesn't follow the sort: it still picks the newest live game.
- **Search** (the user, 2026-10-24): a box in the header keeps the games with a player whose name or connect code has the text (any case, as Replays > Highlights' search); no match says so. Not remembered.
- **Games** (board card, 2026-12-09): with live games of two games or more, their pictures alone (Home's chips
  folded, in the game's colour when ticked) sit right of "Live games". A click leaves a game's games out of the list or
  brings them back; one stays ticked, and when every ticked game's games have ended the list shows all. Not
  remembered, as the search; the featured game stays as it is. On a narrow page (under 640 px) the search and sort wrap
  as one onto a line of their own, the search taking its width.
- **Modes** (bug report #1169, 2026-12-30): a filter button left of the search opens Ranked, Unranked, Direct, Room and
  2v2 with a tick box and their number of live games each, and Reset under them. None ticked (the default) shows every
  mode. It is filled while any is ticked, is remembered on the computer as the games are, and Auto play picks only from
  it; the featured game stays as it is. One small button, because the bar has no room for more on one line at a middle
  width.
- **Double click** (board card, 2027-01-02): one anywhere on the featured game watches it, as its Watch button does (the
  list's rows watch at the first click).
- **Stock icons of a mod's game:** P+'s icon when P+ has the character (game-stage-tables.md, Characters), else the
  game's picture in a circle (as the hover card's game) in its place.
- **A stage without a picture:** stage pictures come off the player's own copy of the game (P+'s game assets, a mod's
  card), so a game that is not on the computer has none (vBrawl on a Mac with P+ alone, 2026-12-10). Its row, the
  featured game and the featured card show the game's picture (its logo, or its box art) on a tile of the game's
  colour (`themeColor`, the launcher's own for P+), and a landscape on that colour when the launcher has no picture of
  the game either.
- **Watch** opens the playback Dolphin. With one already open, it **switches** what that Dolphin plays (`commandId`). The old stream's WebSocket closes, and the new game catches up from its start (§6.2). In Dolphin the old game's match ends first: the session stops at the next loop top (also while paused, held at the end or buffering), the game leaves the match as after a quit of a 3-4 player match (LOCAL's `quitLeft`, no GAME!), and the new game is armed only once the game is out of the match scene (`PlaybackStopping`). Armed earlier, it took over the running match and never passed its barrier (the user, 2026-10-14). The row being watched is marked "Watching". This is a departure from Slippi, whose spectating is per-broadcaster, chosen by the user (2026-10-13).
- **Auto play** (a toggle above the list, off by default, remembered in the launcher's local storage): see §6.2 "When the stream ends".
- **Spectate files:** `Spectate/` in the playback User folder is cleared at launcher start.
- **Save Spectated Games** (Settings > Replays, on by default; the user, 2026-12-24, bug report #1028: spectated games couldn't be watched again, as only clipped ones were kept). A game watched to its end, a Multiview cell's too, is copied to `<Root Replay Folder>/Spectated/<date> Spectated <Mode> G<n> - <names>.brep` and listed in Replays > Spectated.
  - To its end: playback holds there, or went on to the set's next game (its status, `ManualClips::on_watching`). A game left before that is not kept, so a look at many games doesn't fill the folder, nor is one that was cut.
  - It is the copy a clip of the game keeps (highlights.md), so a game has one file; the same game watched again, also after the launcher restarted, adds none. With the setting off, a clip still keeps its game.
  - A room's game watched while sitting out is still kept only with a clip.

### 6.2 Playback Dolphin, `mirror` mode

- **Live edge:** the newest frame on disk minus a 3 s buffer. Live playback holds the buffer between 2 and 4 s by nudging speed between 0.98x and 1.02x, using the throttle factor the speed control already uses. If the buffer empties, the game holds its frame with "Buffering…" and resumes at 2 s, instead of stuttering.
- **Controls:** everything a replay has (`replays.md` §6.4: Space, Left/Right, comma/period, minus/equals, H, the seek bar). Additions:
  - A **LIVE** button and hotkey (End) that jumps to the live edge.
  - The seek bar shows the received part and the live edge moving.
  - "-12 s" beside LIVE while behind.
  - Fast-forward stops at the live edge and switches to LIVE.
  - (2026-10-14) A live game's seek bar ends at the live edge, so live is its very end; the 3 s buffer past it isn't drawn. A seek or jump reaching the live edge is Go Live. Every forward run of a live game (catching up, a seek, a jump) draws one frame in 15, so it never looks frozen.
- **A game watched from its start plays from its start** (the user, 2026-10-14, replacing "always catches up" for that case): a spectator who is there when a game starts (a set's next game, Auto play's next game, or a game clicked in its first 20 s) plays it from its first frame at normal speed, so a tournament's viewers see the whole game, countdown included. Anyone who wants it live presses Go Live (End), drags the seek bar or fast-forwards.
  - (2026-10-19) **About 4-5 s behind the players, not 13+.** The upload trickles from the game's start (§4.3 "The start"), so its headers come in the players' countdown and its first frames about a second after their GO. Dolphin arms the game from its setup alone: its stage loads while the frames are on their way, and the barrier before the countdown waits for the first frames ("Game found, waiting for data..."). The countdown runs while more come, so GO has the live buffer's 2 s in hand and doesn't stop for "Buffering". Whether a spectator's first game catches up is decided at that barrier (more than 20 s there by then), so a game joined well under way still catches up even if its headers came alone first. A game cut while it waits there leaves the match as after a stop ("This game wasn't streamed.") and the stream goes on to its next game.
- **Joining a game well under way catches up to live** (the user, 2026-10-13):
  - Frames run as fast as the machine can, without drawing them (the seek's resimulation mode), with sound off.
  - **Progress is visible:** one frame in every 15 is drawn, so the game visibly fast-forwards. An overlay bar reads "Catching up to live · 2:14 / 4:05 · about 20 s". Its end is the moving live edge, and the time left comes from the measured catch-up rate. The seek bar's playhead runs toward the live edge.
  - At the live edge the overlay fades, sound comes on and normal live play starts.
  - (2026-10-21) The top-left corner also shows "Catching up to live (5%). Click to watch", as a highlight's fast-forward does. The percentage runs from where the catch-up started to the moving live edge.
  - Any control (pause, seek, step) stops the catch-up where it is, and LIVE starts it again. A click on the game (not on the overlay) is Play there (the user, 2026-10-21), not pause: the catch-up stops and the game plays on at normal speed from that frame, behind live.
  - (2026-10-22, bug report #103) A seek or jump made during this catch-up keeps the sound off while its fast-forward runs; sound comes on where normal play starts. Before, the click on the bar unmuted at once, and the skipped frames' sound effects played in bursts.
  - (2026-11-16, bug report #309) Every other forward run of a live game (Go Live's catch-up, a seek or jump made after this catch-up stopped) is muted too while it runs; sound comes on where normal play starts. Before, they kept their sound: paused during the catch-up, played, then a click ahead on the bar, the same bursts came out.
  - The catch-up rate has to stay well above 1x, because the live edge keeps moving. That rate isn't measured yet (§8 P0). If a slow machine runs under about 1.5x, the overlay says so ("Your computer is catching up slowly") instead of looking stuck.
- **Sets** (Direct, Unranked, Ranked and room sets alike; in a room without a set, the room's next game with the same players): at the end of a game, a spectator at the live edge sees the game's ending play out ("GAME!", `replays.md` §6.1 step 11), and a second after it the picture fades to a splash, the emissary's emblem over "NEXT GAME COMING SOON" (2026-12-30; before, the recording's last frame froze as "GAME!" began, with "The next game starts soon"). It covers the character select and the next match's loading, and fades out as that match shows. A seek or jump back takes it away, clip mode hides it, and so does the stream's end. Auto play has it too once its countdown has run out. (`Playback::BetweenGames`, `OSD::DrawNextGameSplash` in core/ui; EmissaryRecomp draws the same.) The next game's `SETP` starts it through `queue` mode's next-game path. A spectator who is behind keeps watching, with the next game queued. Every earlier game of the set stays available and can be watched again.
- **When the stream ends** (the set is over, a room's players change, or every uploader left):
  - **Still behind:** playback goes on. Everything is on disk, so a finished stream on the server changes nothing for this spectator.
  - **At the end, with "Close Dolphin after a spectated game ends" on** (launcher Settings, default on): the last frame is held for 5 s with the result ("Drsmsh wins 2-1") and "Closing in 5 s · press any button to stay". Then the playback Dolphin closes, and the launcher comes to the front on the Spectate tab, ready for the next pick. The launcher ends Dolphin's process, so Dolphin saves its settings just before it asks (status `close`): a resolution set while watching, with the Settings window still open, is kept (the user, 2026-10-14). That Dolphin's settings are its own (Settings > Replays & Spectating), not the Netplay Dolphin's.
  - **Any input** cancels the countdown. Dolphin then holds at the end like a finished replay: seekable, and Play closes it.
  - **With the setting off:** Dolphin holds at the end like a finished replay from the start, with no countdown.
  - The setting travels in the comm file (`closeOnEnd`), so a change applies from the next game watched.
  - **With Auto play on** (the user, 2026-10-13), this takes the place of both the countdown and the Close setting:
    - When playback reaches the stream's end, Dolphin counts down **"Next game in 5 s."** above the seek bar, with an **X** on its left (stay on this game: the countdown is gone for good) and a ring of the time left on its right; **clip mode holds it** until clip mode ends (2026-11-20, so a player clipping the game just watched is not taken away from it; before, the launcher switched the moment the end was reached). A seek back from the end stops it; back at the end it counts from 5 s again. Then its status says `next` (comm `autoPlay`, status `nextIn`), and the launcher switches the open playback Dolphin to the **most recently created** live game. That is the newest set by start time, leaving out the stream just watched, any game the spectator plays in, and, when the Spectate tab's games filter has games picked, every game of a game it didn't pick (2026-12-09; the filter is the tab's and remembered on this computer (PR #95), none picked at first, which is every game, and a Reset arrow after the icons unpicks them all; a remembered release of a mod that has since been updated opens as its release now, and a game the games table no longer has is left out; with games picked that have no live game the list says so, with a Reset; a picked game keeps its icon after its last live game ends, and Auto play waits for a picked game's live game). While the launcher waits for a live game, the X stays (with its "Waiting for the next live game..." line) and ends the wait.
    - It catches up to live as any switch does.
    - The launcher fetches `/v1/live` once at that moment, so this works even when the Spectate tab isn't showing.
    - A set's next game is not the end of the stream: Auto play stays for game 2, as without it.
    - **Clip mode holds a set's game at its end too**, with or without Auto play (2027-01-02, bug report #1288: a clip of a game's last seconds was lost as the next game started). Clip mode left there, "Next game in 5 s." counts down first, with the same X (this game stays until Play); left before the end, the game plays on and the next one follows with no countdown. The Close setting's countdown waits for clip mode as well. Play at the game's end in clip mode plays the clip again. (`HeldForClip` in `ReplayPlayback.cpp`.)
    - Auto play **overrides** "Close Dolphin after a spectated game ends" (the user, 2026-10-13): with Auto play on, Dolphin never closes at a stream's end. With no other live game, it holds the last frame with "Waiting for the next live game…" and the launcher polls `/v1/live` every 3 s until one starts.
    - Turning Auto play off while watching takes effect at the next end.
  - **Why not close at once:** that cuts off the last KO and the result. **Why not black:** an empty window looks broken and gives the spectator nothing to do. Clicking another game from the end screen switches to it, as always.
- **Watching while playing or queued** (bug report #17, 2026-10-15): Spectate works while the player's own game runs (a queue, a set, a room). Both Dolphins boot the same patched SD card: Dolphin opens it shared (`SDCardFileStorage`), and the launcher leaves a card one of its Dolphins has open as it is (`installPluginOnSdCard` `inUse`: no read-back, no repair, no fresh copy). If that card needs an update (a launcher update brought a new plugin while the game ran), Spectate says to close the other Dolphin first. Before, on Windows, the running game held the card exclusively: Spectate failed with "Another Dolphin is using the game files", and the failed repair deleted the card's manifest, so the next start copied the 2 GB card again.
- **Waiting costs nothing:** a playback that stands still (buffering, paused, held at the end) sleeps until frames or a control come (`PlaybackWait`), and lets the GPU thread sleep after each redraw. Before, the CPU thread polled every 100 us and the GPU thread never slept: two busy cores for as long as the wait lasted (bug report #17). Measured on the GUI Dolphin.exe too (bug report #67, 2026-10-20, `harness/tools/spectate_gui_idle.py`: the 0.1.90 Dolphin.exe, D3D11, a stream fed at 1x, thread cycles from QueryThreadCycleTime): buffering and paused, the CPU thread 0.0 % of a core and the video thread 0.4-0.5 % (the process 4-5 %), with the redraws going on; the stall tracer logged 41 s without a field at 0 ms on both. A catch-up (5.7x) presented ~23 new frames a second, the 1 in 15. #67's own log (4.4 s, 1.4 s and 13.5 s with both threads busy) was an old one, written by 0.1.77 on 2026-10-15 before this fix; across the bug reports' playback logs, every busy stand-still is from a build before it, and the 78 stand-stills of 1 s or more since (2,003 s) used 0.0 % (CPU) and 0.2 % (GPU) of their time.
- **Desync recovery** (`game-code.md` §11): the restarted game is just the next game in the stream.
- **A spectator checksum that differs:** "Lost sync with this game" and a jump to the next game. The spectator's launcher reports the frame to mm. That makes spectators a free desync canary for settings nothing pins yet.
- **Another build:** a spectator whose `SIM_VERSION` or build differs gets the replay check's message ("recorded with X, you have Y") and an update prompt. Spectating has no "Play anyway", because a live game would only lose sync.

### 6.3 Who can watch

- Watching requires being logged in, as joining rooms does. This allows per-account and per-IP rate limits on `/v1/live`.
- Every mode is listed: Ranked, Unranked, Direct and rooms (the user, 2026-10-13).
- **"Show my games on the Spectate tab"** (launcher Settings, on by default; the user, 2026-10-13; "Let others stream my games" until 2026-10-21). Description: "Streams inputs to the server for others to spectate you. Very minimal network load. Your opponent's setting may still show the match. Ranked games are always sent to the server to check results, and shown only if a player allows it." Since the Settings review (2026-12-11) the description is only "Your match still shows if your opponent allows it." Behaviour:
  - Off means this player's game uploads nothing, not even digests, except in Ranked.
  - The game is still streamed from any other player who has it on.
  - Only a game where every player has it off is not listed.
  - **Ranked** (the user, 2026-10-21): its games are always streamed, one player's game the primary and the other's the witness, as the server's record of the set; the setting only decides whether it is listed. The server checks a game only one player reported against it (`spectate-protocol.md` §1.1). `MM_RANKED_STREAM=off` turns that off.
  - The setting travels in the matchmaking ticket, so a change applies from the next match.

### 6.4 Spectator chat

The user's decisions (2026-10-13): a chat window for everyone watching a game; **the players in that game never see it**; unencrypted is fine if end-to-end encryption doesn't scale, losing the lock icon.

**Why it isn't end-to-end encrypted.** Today's chat (`design/chat.md`, `chat-protocol.md`) is pairwise: each message is encrypted once per other member, at most 3 copies in a 4-member group, and a box is up to 512 B. That doesn't scale:
- With 1,000 spectators, one message is 999 boxes, about 500 KB. That's far over mm's 8 KiB packet and a lot of upload for whoever typed it.
- A group key (Signal's sender keys, MLS) would fix the size. But every join or leave would mean redistributing keys among up to 1,000 members, and spectators come and go all the time.
- It would also protect nothing. Anyone logged in can open the Spectate tab and join the chat, so a reader doesn't have to break anything; they just watch the game.

So spectator chat is **in the clear to mm, and encrypted on the wire by TLS** (it travels on the spectator's WebSocket, §3.2). The window has **no padlock**, and no names on its title bar: where the padlock was, an eye and how many watch; hovering the eye lists who watches, "name (code)", in columns of 20, at most 100 and "+N" for the rest (Sarah, 2026-11-15, bug report #299). A click on the eye opens a plain window titled "Spectators" with everyone watching, exactly as wide as the widest "name (code)" can be (15 of the widest name characters, an 8-character code; only its height can be changed), which loads 200 more each time it is scrolled to its end (`GET /v1/live/{id}/spectators`) and draws only the rows on screen, so 10,000 spectators don't slow the game down (Sarah, the same day; `spectate-protocol.md` §4.1).

**Players never see it:**
- Spectator chat is its own group kind, `spectate:<stream>`. Only spectator WebSockets join it, and mm never sends it on a game's online connection (ENet). A player's Dolphin has no way to receive it.
- mm refuses to let a player watch a stream they are playing in ("You're playing in this game."). The launcher shows no Watch button on the player's own rows, so they can't read it from the launcher either. Players' own chat stays end-to-end encrypted between them; spectators never get it.
- The rule can't stop a friend from relaying spectator chat to a player some other way. That's out of scope.

**Where it's drawn:** in the playback Dolphin, with the same `OnlineChatUI` window players know: the same look, hotkey, typing, Ignore/Report menu, and drag, resize and folding to the title bar at the top.
- The playback Dolphin stays without credentials and without an internet connection (`replays.md` §6.2). The launcher holds the watch stream and passes chat to Dolphin in a file next to the comm file, `<comm>.chat.json`, as it already passes the games (`spectate-protocol.md` §4.1). (Built 2026-11-15 that way instead of the loopback socket proposed here: it is as private, in the launcher's own folder, and needs no port, token or second channel.)
- Lines the spectator types go back in the playback status, as the replay list's buttons do, and the launcher sends them. A line typed shows at once.
- Ignoring uses the same shared `chat-hidden.json`. The launcher reads it from the netplay User folder, and Dolphin's Ignore goes back to the launcher, which writes it as today.
- Report sends the reported spectator's newest line (accounts adds the 20 before it).
- The launcher's Disable Chat hides it too, and the chat key is the game's.

**Server (mm):**
- Text goes through the same cleaner as players' chat (`common::chat::clean_text`), with the same 100 code points and 300 bytes. mm cleans it before fan-out, and Dolphin cleans again before drawing.
- Names come from mm.
- A spectator who joins gets the last 20 lines.
- **Limits:**
  - Per account: the same 5 in 5 s and 30 a minute as players' chat.
  - Slow mode grows with the crowd: one line every 3 s per account above 50 spectators, every 10 s above 200.
  - At most 5 lines a second are delivered per game. Over that, the line is refused with "Chat is busy. Try again in a moment."
- **Reports:** mm keeps each stream's last 200 lines in memory. A report names the line, and mm stores that line and the 20 before it from its own copy in `chat_reports` as verified (mm saw them, so no signatures are needed). Admins see them in `admin chat-reports` as today.
- The chat ends with the stream, 10 min after the set. Nothing is written to disk except reports.

## 7. Aspect ratio in playback (checked 2026-10-13)

- **The launcher pins it:** `build_playback_dolphin_args` builds on `build_netplay_dolphin_args` (`launcher/src-tauri/crates/dolphin_base/src/netplay_args.rs`), so the playback Dolphin also gets `-C SYSCONF.IPL.AR=True`. Spectating uses the same function.
- **Dolphin pins it:** `PinScreenSetting` runs at replay start (`GameplaySession.cpp:6237`), as at match start (`:6070`). It runs before the seeds and the match scene, so playback and `mirror` play with the screen setting at 16:9, whatever the spectator's Wii or Options > Screen say.
- **Gap 1, no test:** `test_screen_ko_aspect.py` covers live play only. Add a test that plays back that test's screen-KO game on a fresh Dolphin with `SYSCONF.IPL.AR=False` and the screen setting poked to `0x00`. Pass: every frame's checksum equals the file's.
- **Gap 2, old replays:** a replay recorded before 18e14c7a (2026-10-13) by players who **both** had 4:3 played consistently at 4:3. Playback now forces 16:9, so such a replay loses sync at its first screen KO. Playback reports that as a checksum difference rather than playing it wrong. The window is about a day, the case needs both players on 4:3, and `SIM_VERSION` was not bumped. Proposed: leave it, since a bump would refuse every older replay, including the fine ones.

## 8. Plan

| Phase | Work | Done when |
|---|---|---|
| **P0 Measure** | The game's real per-player traffic (`netsim_bench`); catch-up resimulation speed (seek to the end of an 8-min replay) on the Mac and a low-end Windows machine; the VPS's bandwidth cap | Numbers in this doc |
| **P1 Safety harness first** | `netsim` shared uplink; T1-T3 scaffolding with off/forced modes; writer thread priority (useful on its own) | "Forced" shows harm in T1/T2; "off" baselines recorded |
| **P2 Upload** | mm: channel, primary/witness, validation, live store, kill switch (default `off`). Dolphin: uploader on the `Rooms` thread, pacer, backoff, digests, telemetry | T1-T4 pass |
| **P3 Watch** | mm public listener + WebSocket, nginx location; launcher download to file; Dolphin `mirror`, LIVE, buffer, sets; the §7 playback aspect test | A harness spectator watches a Direct set and a 4-player room game with every checksum equal; joins mid-game; survives a takeover |
| **P4 Spectate tab + chat** | `/v1/live` list, the tab, settings ("Let others stream my games", "Close Dolphin after a spectated game ends"); spectator chat: mm group, limits and reports, the launcher's loopback channel, `OnlineChatUI` without the padlock | Storybook stories like Public Rooms; launcher tests; a harness spectator chats while a player's chat status shows no spectator line |
| **P5 Rollout** | Staging (T5), then `witness`, allowlist `on` (T6), then everyone | T6 shows no change for allowlisted players |

## 9. Open questions

Answered 2026-10-13:
- opt-out per uploader, with "Your opponent's game may still stream the match." in the description;
- Ranked listed with no extra delay, and Direct listed;
- joining always catches up to live, with visible progress;
- newest first;
- "Close Dolphin after a spectated game ends", on by default;
- spectator chat, unencrypted, never shown to players.

1. **Max spectators per game:** none at first. The counts above show the box can take it.
2. **Saving chat with a spectated game:** spectator chat isn't recorded anywhere. Should a spectated game saved to Replays keep its chat? Proposed: no.
