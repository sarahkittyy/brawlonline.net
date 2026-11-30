# Spectating Other Games rooms

_2026-11-30. Spectating for the whole-machine sessions of Other Games rooms (any GameCube disc; `docs/design/brawl-mods.md`), built the way P+ spectating is (`docs/design/spectating.md`, `docs/spectate-protocol.md`): the players upload only their confirmed inputs, under the same pacer and backoff, and a spectator's own Dolphin rebuilds the game. Test game: Super Smash Bros. Melee NTSC 1.02 (`GALE01`)._

## 1. What it is

- **A spectator never takes a player slot.** It is not in the room's slots, not in GekkoNet, has no P2P link to any player and sends nothing to them. Players see no difference.
- **Players are not stopped and send no machine image.** A late joiner gets a 10-48 MB machine image while every player waits at frame K (`brawl-mods.md` §6.7). A spectator never asks for one.
- **Generic.** Nothing in it knows the game: it works for any disc an Other Games session keeps in sync, because it is that same session replayed.

## 2. Why inputs are enough

A whole-machine session is a pure function of its boot and its confirmed inputs. Every player's machine boots the same disc with the same pinned configuration (`MakeNetSettings`) and clock (`rtc`). It runs each frame between the same two boundaries (a VI field, or Brawl's loop) with the same four 48-byte inputs. A late joiner's image is checked against the players' (`FullChecksum` at the epoch), so it changes nothing about the machine the others run. A spectator that boots the same disc and runs every frame with that frame's confirmed inputs is one more machine of the session.

What else the players' machines do, and the stream carries it:

| On the players' machines | In the stream |
|---|---|
| Each frame's inputs (pads, Wii Remotes, plugged or not, requests) | `MFRM`: the four 48-byte inputs as the frame last ran with them |
| An epoch's code-cache reset at frame K (`StartEpoch`: instruction cache and JIT blocks for RAM) | `MFRM` frame flag `FRAME_EPOCH` on frame K |
| An epoch's slot swap (`SwapSlots`) | `MFRM` frame byte `move` (`INPUT_MOVE`'s format) |
| The session's clock, boundary and the host's codes | `MHDR` |
| The saves the session booted with: the session NAND's game files (Wii: the build's save or P+'s template, the Mii database, SYSCONF; `PackNand`, as a joiner's image has them) and the memory cards' files (GameCube: the build's store, `Saves/<build>/GC/`) | `MBOT` |
| The host's controller on each VI field of a boot it played alone (`LatchBootInput`: every room's host on a Brawl-boundary disc, whose boot a mod's menu or Brawl's save prompt may wait on) | `MBOT`, as runs of fields |
| Each frame's checksum (the one players compare, `SaveChecksumWithSlice`) | `MFRM`, per frame: the spectator compares its own |

The SD card (Wii mods) is not carried: the spectator plays its own copy of the build's card, through the session's card layer as the host does, and it must be the same bytes. `MHDR` carries the host's card root (`sd`, the root joiners compare); a spectator whose card differs, or that has its card on or off when the host's was not, stops at boot with why (`WatchCheckCard`: "your SD card is not the host's (another release of the mod?)") instead of playing out of sync. Joiners get a differing card synced from the players; a spectator, with no link to them, does not. Nor is a desync repair that loads an image on the uploading player. The spectator reports any of them as a checksum difference ("Lost sync with this game at frame N."), never as a wrong picture.

Without `MBOT` a spectator diverged at once on vanilla Brawl with the host alone (frame 1: the host's boot had port 1 plugged in at rest, the spectator's had it unplugged, and frame 0 read the pad), and a host with saves (a real Brawl save, a Melee card) boots on data the spectator does not have.

## 3. Data path

```
 players' Dolphins                          mm                               spectator
 ─────────────────                          ──                               ─────────
 MachineSession: each confirmed frame       room's live match "mods.CODE.n"  launcher or harness: the stream
   → Stream::Recorder (CPU: a copy)          (its members as they change)      → a growing file
   → its thread: MFRM chunks (deflate)      offer/role/digest/takeover as P+  Dolphin "watch": boots the disc,
   → Online::Spectate uploader ── ch.1 ──▶  keeps the chunks (64 MB/stream)    runs each frame from the file,
     (pacer, LEDBAT yield, backoff)          GET /live/{stream} (NDJSON) ──▶   compares every checksum
```

### 3.1 The stream (`Rollback/MachineStream.h`)

The `.brep` chunk framing (20-byte header with FourCC, flags, lengths and CRC-32; deflate), so mm's checks and relay carry it unchanged:

- **`MHDR`** (JSON, once): `{"kind": "machine", "matchId", "gameId", "build", "boundary": "vi" | "brawl", "rtc", "startFrame", "codes" (hex of the machine image's packed codes), "boot" (the boot's bytes), "sd" (the session card's root, `SDCard::RootHex`; "" with none)}`.
- **`MBOT`** (binary, stored as is): the boot (`Stream::Boot`), `u32` raw size then deflate of: `u32` size and the NAND (`PackNand`'s layout, empty for a GameCube disc); `u32` count and per card file `u8 slot, u16` name length, name, `u32` size, bytes; `u32` count and per run `u32` fields and a 48-byte input. Split into parts of 60 KiB (mm's upload chunk is 64 KiB), right after `MHDR`. Only a player who booted the session has it (a joiner's machine came from an image): its header says `"boot": 0`. A real Brawl save (16.6 MB, mostly an empty `collect.vff`) is about 155 KB.
- **`MFRM`** (binary): `u32 first_frame, u16 count, u8 version (1), u8 0`, then per frame `u32 checksum, u8 flags, u8 move` and the four 48-byte inputs (deflate takes care of what repeats). Up to 60 frames, **aligned to multiples of 60 in absolute frame numbers**, so every player's chunk of a range is the same bytes: a witness's digest and a takeover's `from` line up.
- **`MEND`** (JSON): the session ended (`{"frame", "why"}`). Only the session's last player sends it; a player who leaves while others play on just stops uploading, and mm hands the stream to another player's upload.

A stream file is `BMSTRM\x01\n`, then the chunks.

Size: Melee with one or two players and the seeded test input records about 0.3-0.6 KB a second (measured, §6). The stream's budget is 64 MB (`MAX_STREAM_BYTES`, mm's `machine_budget`).

### 3.2 Players

- **Recording** (`RecordConfirmed`): at each frame's top, the frames no rollback can change any more (`current - MAX_ROLLBACK_FRAMES - 1`, as `History`) go to the recorder with their checksum. The CPU thread only copies each one (about 200 bytes). The recorder's thread (background priority, as the replay writer) builds the chunks.
- **Epochs**: `StartEpoch` first hands the recorder every frame before K (all confirmed then), then marks K. `SwapSlots` relabels the whole history ring, so swaps made after frames the recorder has not taken yet are undone as it takes them.
- **The boot**: the Wii NAND is packed once its saves are set up (`Machine::BootNand`, after `InitializeWiiFileSystemContents`), a memory card's folder before the card reads it (`Machine::BootCard`), and each boot field's input as the host latches it.
- **Uploading**: the room's `mods-state` names its stream (`"stream": "mods.CODE.n"`, `Machine::SetStreamMatch`). The recorder starts with the session's first frame here once it is named (the frames wait in the 16384-frame history until then) and the player allows streaming (`[Online] StreamGames`, the launcher's "Show my games on the Spectate tab"). It hands each chunk to the P+ spectate uploader (`Online/Spectate.h`) as one long game (`GameInfo::max_bytes`). **Every rule of §4 of `spectating.md` applies unchanged**: one 256-byte packet in flight, the LEDBAT yield on mm's round trip, the trickle in the first 10 s, and pauses on late frames, rollback depth and ping, here measured by the machine session (`Machine::GetLinkHealth`: frames presented over 25 ms after the one before, a 2 s average of rollback depth, the worst link's average ping). Nothing new runs on the CPU thread, and nothing is sent to other players.

### 3.3 mm

- **The match**: a room's spectator stream is a live match `mods.<CODE>.<serial>` whose players are the room's members (`LiveBook::sync_mods_match`, called whenever they change; a member who left stays one so an upload it handed on is still taken). Mode `mods`.
- **Roles**: the room's host (whose stream starts at the session's boot) is the primary as soon as it offers. Members who joined later are witnesses: their streams start at their join's frame, and their digests check the primary's chunks from there. A takeover goes to a witness from the next 60-frame chunk mm needs.
- **Checks**: machine chunks only in a mods match and P+ chunks never in one; `MHDR` names the match; `MBOT`s only between it and the first frames (a takeover's uploader skips headers); `MFRM`s are contiguous, aligned and sized; 64 MB per stream.
- **Relay**: as a P+ game (`GET /live/{stream}` on the loopback listener, then accounts' `/v1/live/{id}/watch` to launchers).

### 3.4 Spectator (`Options::watch`)

- Armed from the stream file (`{"watch": "<file>"}`, `PPR_MACHINE_SESSION`): the header gives the clock, boundary and codes. The launcher (or the harness) boots the same disc. No network, no slot, no controller. The header must say `startFrame` 0: a spectator starts at the session's boot. It waits (up to 30 s) until the file holds the whole boot, then boots on it: its NAND becomes the host's (`UnpackNand`, the join path's), its cards the host's files in a folder of its own (`GC/Session/`, never written back, nor is its NAND to any store), and while it boots each field's input is the host's (`WatchBootInput`).
- At its first boundary it is the players' frame 0. Each frame comes from the file (`WatchWait`); `FRAME_EPOCH` applies the epoch's effects first. Every frame is saved as the players' are (the snapshot ring is what computes the checksum), and its checksum compared (`WatchCheck`).
- **Live**: at 1x, as far behind the stream's newest frame as it started (frames come a 60-frame chunk at a time); with nothing to run it waits until 2 s are in hand.
- **Catching up**: more than 10 s behind (a spectator who came late) it runs frames as a rollback's re-runs run (not presented, not throttled), showing one frame in 15, until it is 3 s behind. The status reports the rate.

## 4. Players come first

The order things give way is P+'s: the uploader stops first (spectators buffer), then the recorder's thread falls behind (its queue grows: about 200 bytes a frame), never the CPU thread, the GPU thread, audio or the session's traffic. What the players' machines do that they did not before:

1. One copy of a confirmed frame into a queue per frame, under a mutex nothing else on the CPU thread waits for.
2. A background thread that deflates 12 KB once a second.
3. The P+ uploader's traffic, at most 2 KB a second and normally 0.3-0.6 KB, under its backoff and yield, on the online connection the game already keeps to mm.

## 5. The launcher

- **The list**: `GET /v1/live?machine=1` adds Other Games rooms' streams (mode `mods`). Without it accounts leaves them out, so a launcher from before this sees the list it always did.
- **A row**: "Other Games · <room code>" and the room's members by name (mm lists them as they come and go). There's no stage or characters, since nothing in the stream knows the game. A player can't watch their own room (they are its members).
- **Watching** (`spectate_client.ts` `handleMachine`, `machine_stream_file.ts`): the watch stream from the session's boot (no `?game=`) goes into `<playback User folder>/Spectate/<stream>/session.mstr`. Once its `MHDR` is in, `ModsManager.spectate` starts the player's own copy of the game (the build with the room's build hash, else one of the same disc ID) with `--machine-watch <file>` in place of `--mods-room`. It is the netplay Dolphin, as for a room. With no such game the row says to add it in Other Games first. A disc ID can match another revision of the game (Melee 1.00 and 1.02 are both `GALE01`), which plays out of sync. Not run end to end: a launcher has not started a spectator yet (the spectate client is tested against a fake server, Dolphin's `--machine-watch` on its own).

Not built yet:
- **Late spectators of long sessions**: a spectator always starts from the session's boot and catches up (§6: Melee at about 14x real time, so an hour's session takes about 4 minutes). For sessions of hours, spectators could hand each other machine images (taken by a spectator whose checksums matched for 6 s, which covers all of RAM, never by a player).
- **Watching from the room window** (a member without a slot) and the playback Dolphin's controls (seek, Go Live): a spectator plays forward only.

## 6. Test: Melee 1.02, vanilla Brawl

`harness/tools/machine_watch.py` runs an Other Games session of a disc with seeded test input (`PPR_MACHINE_TEST_INPUT`), every player recording its stream, and a spectator following the host's stream file:

```
python harness/tools/machine_watch.py run/scratch/watch --iso <Melee NTSC 1.02> --exe <dolphin-emu-nogui> \
    --players 2 --rtt 60 --seconds 120 --watch-after 40 [--join-at 30]
```

`--template` gives the players a User folder (saves in `NetplaySave/`, P+'s template's place), never the spectator, whose saves can only come from the stream; `--env PPR_MACHINE_CARD_DIR=<dir>` gives the players a memory card. `--boot <launcher .dol>` boots a mod (the disc stays the default disc) and `--sd-card <image>` links an SD card into every instance (`--spectator-sd-card` another one for the spectator). It passes when the spectator's checksum equals the stream's on every frame it ran, it ran most of what was recorded, both players' streams hold identical frames, and (`--join-at`) the spectator crossed the join's epoch in sync.

Results: §6.1.

### 6.1 Results (2026-11-30, gpu-04, Null video)

`harness/tools/machine_watch.py` and `harness/tests/test_machine_spectate.py`, Melee NTSC 1.02, seeded test input from frame 600, netsim at 60 ms round trip (2 ms jitter) between players:

| Run | Players | What | Spectator: frames checked / differing | Other |
|---|---|---|---|---|
| solo | 1 | spectator from 5 s, 60 s of play | 3,351 / 0 | stream 29.6 KB for 3,633 frames (490 B/s) |
| two-late | 2 | spectator from 45 s (catch-up), 100 s | 5,749 / 0 | caught up at 842 frames/s (14x real time; gpu-04, Null video); 770-809 rollbacks a player; both players' streams equal on all 5,997 common frames |
| join | 1+1 | player 2 joins at 30 s (epoch, code caches reset) | 5,144 / 0, across the epoch | the joiner's stream equals the host's on all 3,486 common frames |
| online (pytest) | 1+1 | host uploads through mm; a relay writes the file from `GET /live/{stream}`; a member joins (witness); the host leaves (takeover) | 2,656 / 0, across the epoch and the takeover | the joiner's game became primary and uploaded on |

**Players with and without recording** (3 runs each, 2 players, 120 s, the same seeds; the only difference on their side is the recorder, writing the stream to a file: no upload to mm, and before `MBOT`):

| | Recording on | Recording off |
|---|---|---|
| Late frames (presented over 25 ms after the one before), per player | 6, 2, 7, 5, 5, 5 (mean 5.0) | 5, 9, 9, 5, 8, 7 (mean 7.2) |
| Rollbacks per player | 961, 982, 955, 967, 951, 972 (mean 965) | 974, 965, 959, 966, 957, 963 (mean 964) |
| Desyncs | 0 | 0 |
| Stream | 64.6 KB per 120 s (540 B/s) | |

The upload to mm was not measured against no upload here. It is the P+ uploader with its rules unchanged, fed this session's own late frames, rollbacks and ping; its safety tests (`spectating.md` §4.5) were written for P+ games and were not run on these streams.

Rerun after the code was trimmed (same setups): solo 3,314 frames checked / 0 differing; two-late 5,741 / 0 (both players' streams equal on 5,981 frames); join 5,721 / 0 across the epoch (4,092 common frames equal); online 2,638 / 0 across the epoch and the takeover.

### 6.2 Wii and saves (2026-11-30, gpu-04, Null video)

Vanilla Brawl (RSBE01) as the Wii test, and the boot (`MBOT`). Before it, vanilla Brawl with the host alone lost sync at frame 1 (frame 0, after the 1,531 game frames of the boot, matched); two players booting together (no boot input) matched 5,355 frames.

| Run | Disc | Players | What | Spectator: frames checked / differing | Other |
|---|---|---|---|---|---|
| solo | Brawl | 1 | host alone (it plays the boot), spectator from 5 s, 90 s | 3,595 / 0 | stream 32.6 KB |
| save | Brawl | 1 | as solo, the host's NAND with a real Brawl save (16.6 MB), the spectator's with none | 3,573 / 0 | stream 187 KB, of which the boot about 155 KB |
| late | Brawl | 2 | both with the save, spectator from 50 s (catch-up), 120 s | 5,300 / 0 | about 620 rollbacks a player; both players' streams equal on all 5,553 common frames |
| card | Melee | 1, then 1+1 | an empty card: Melee writes its save (88 KB `.gci`) and the host keeps it; then a session that boots with it, player 2 joining at 30 s | 3,314 / 0, then 5,122 / 0 across the epoch | |
| online (pytest) | Melee | 1+1 | as §6.1 with the boot | 2,622 / 0 | |

Not run: a host whose save makes the spectator differ without `MBOT` (the spectators above had no saves of their own, so they only matched by playing the stream's).

Rerun on the final code (after formatting fixes): Brawl with the save only the host has 1,782 frames checked / 0 differing; Brawl, two players, spectator from 45 s, 4,125 / 0; Melee with the card, a join at 30 s, 5,122 / 0 across the epoch; online (pytest) 2,607 / 0. cargo test (mm, common, accounts) passes.

### 6.3 A mod with its SD card: P+ (2026-11-30, gpu-04, Null video)

P+ booted from its Netplay launcher on vanilla Brawl with its 2 GB SD card (1.95 GB in use), the same image linked into every instance:

| Run | Players | What | Spectator: frames checked / differing | Other |
|---|---|---|---|---|
| solo | 1 | spectator from 5 s, 120 s | 6,485 / 0 | stream 57 KB for 6,912 frames |
| late | 2 | spectator from 45 s (catch-up), 150 s | 8,469 / 0 | about 1,000 rollbacks a player; both players' streams equal on all 8,680 common frames |
| late, with the card check | 2 | spectator from 30 s, 120 s | 6,561 / 0 | both players' streams equal on all 6,807 common frames |
| another card | 1 | the spectator's card differs from the host's in one byte of each of its 12 Gecko code files | before the check: lost sync at frame 19, silently; with it: stops at boot ("your SD card is not the host's") | |

Not tried: a card that differs only in files the game reads late (the check covers any byte: the root hashes the whole card), REX or another mod.

