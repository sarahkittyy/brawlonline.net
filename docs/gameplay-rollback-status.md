# Gameplay-only rollback: status

> **History.** Written before 2026-10-09, when Dolphin was developed in a separate local repository. Its branches (`rollback-fixes`, `gameplay-rollback`, `linux-build`, ...) were folded into this repository's `dolphin/` without their history, so the Dolphin commit hashes below are not in this repository. Dolphin is now developed here, on `main`.

Branch `gameplay-rollback` in the worktree `dolphin-gprb/` (off `rollback-fixes`, merged with `rollback-fixes` at `a1f9ec2685`, at `d36794a6e1` (the online client), at `ad474c0358` (GameBridge, recent codes, Qt session backend), and in Phase 8 with `c27636d256`, `4944245954` and `50e800b9d6`). Not pushed. Head: `7788a27738`. **Default region set: gp-v19** (Phase 8); **gp-v21 since branch `nplayer-determinism`** (P+'s per-port records for all four ports, and the Tmp heap: `docs/nplayer/determinism.md`). **Merged into `rollback-fixes`** (`df44299556`, 2026-10-07), where the gameplay session is now the default online backend and starts matches from the game's own online CSS (Phase 7). Phase 9 (open issue 9, a race in the snapshot code) is on `rollback-fixes` at `001dd0b2df`.

**The session model** (user decision):
- Each player boots and uses the menus alone.
- They connect on the character select, exchange selections and start the same match.
- Only gameplay state is saved and restored during the match.

**Measurement caveat.** One 8-core Windows PC, shared with other agents' Dolphin instances.
- Single core = `CPUThread = False`. Dual core = `CPUThread = True` with P+'s `GPUDeterminismMode = fake-completion`.
- Video `Null`, muted.
- FPS and timings are noisy.

## Tools

All in `harness/tools/`. They need numpy.

| Tool | What it does |
|---|---|
| `gprb_ab.py record` | One instance plays a closed-loop match from a sim-start fixture. Every frame it records the `gfPadStatus` slots the frame consumed (`game_pads`, anchored, see Phase 2). |
| `gprb_ab.py pair` | A and B (different menu histories) load their own sim-start fixtures and get the sync writes (RNG, `g_GameFrame`, gfApplication counter). Then both run freely (no per-frame pauses, unthrottled) with the recorded input, given one of two ways: injected frame-anchored (`--input inject`), or replayed through the SI like the spike did (`--input si`). Their per-frame traces (`frame_trace`) are compared frame by frame. |
| `gprb_late_divergence.py`, `gprb_transplant.py`, `gprb_nudge.py`, `gprb_debug.py` | The Phase 2 investigation. |
| `gprb_synctest.py` | Phase 3 single-instance sync test. |
| `gprb_session.py` | Phase 4 two-instance sessions through netsim. |
| `gprb_traffic.py` | Phase 26: a `gprb_session.py` session through a netsim that classifies every datagram (GekkoNet message types, bundles, control messages, pings): packets and kbit/s per kind and direction over the match, frames per inputs packet; `--dolphin-b` runs the joiner on another build. |
| `gprb_online.py` | Online hand-off: our accounts/mm servers, two logged-in instances, Direct search with `backend="gameplay"`, one match, then a leave or freeze case. |
| `gprb_resimtrace.py` | Instruction-trace diff of a frame's first run against its resimulation. |
| `gprb_rngcmp.py` | Compares two peers' `PPR_GPRB_RNG_LOG` logs frame by frame (newest pass) and shows the first differing `mtRand` calls with their callers. |
| `gprb_changed_mem.py` | Memory outside the region set that changes from frame to frame in a match. |
| `gprb_mispredict.py` | Phase 6: one instance from a countdown savestate with recorded input: `ref` (sync test), `mp` (misprediction sync test), `replay=<pass log>` (a network session's peer, exactly), `--no-rollback` (ground truth); traces compared with a reference; sound sampling. |
| `gprb_passlog.py` | Phase 6: show and edit pass logs (`fix`, `norb`, `flat`). |
| `gprb_memdiff.py` | Phase 6: whole-memory dump diffs outside/inside the set, the DOL objects behind them, and a scan for global list heads whose nodes are rolled back. |
| `gprb_hang.py` | `cdb` stacks of every thread of a hung instance. |
| `gprb_replay_stress.py` | Phase 9: one pass log replayed N times (J at a time), optionally with CPU-burning processes at normal priority (`--burn`); each replay is classified (identical to the ground truth, drift, hang with `cpu_state` and back chain, crash, harness error). |

New harness commands (`Source/Core/Core/Harness/HarnessServer.cpp`), listed under [Harness commands](#harness-commands): `frame_trace`, `frame_trace_config`, `game_pads`, `cpu_trace`, `mem_chunk_hashes`, `disasm`, `timing_nudge`, `gprb_synctest`, `gprb_connect`, `gprb_set_selections`, `gprb_status`, `gprb_checksums`, `gprb_stop`.

## Phase 1: dual core on the new code

**Setup:**
- Experiment 4 of the feasibility spike: identical inputs; A and B with different menu histories; RNG and frame counters synced at the simulation start.
- Run on the merged build, with the spike's PS2 fixtures: Peach vs Game & Watch on Pokémon Stadium 2, items off.
- Compared every game frame, from the per-frame traces: per-port fighter state, the three RNGs, and game set.
- The instances never pause, so the old harness pause crash cannot interfere. The coordinator reports it fixed by `a1f9ec2685`.

**Inputs.** Two recorded closed-loop matches:
- "calm": runs to the 8-minute time limit; game set at frame 29,014.
- "gentle": ends by stocks; game set at frame 22,884.

**Result: runs identical through game set** (raw: `run/qa/gprb3/m1-*.json`).

| Input given to A and B | Single core | Dual core |
|---|---|---|
| Frame-anchored injection (Phase 2 fix) | **4 / 4** | **6 / 6** |
| Through the SI, as the spike did | 0 / 4. All diverge at frame 214 (the first input after GO). | 2 / 6. The others diverge at 214, 8,775 and 8,783. |

**What this shows:**
- **Dual core is not worse than single core** once the input is anchored to the game frame. 6 of 6 full matches were bit-identical in every compared field through game set, including a full 8-minute match.
- The spike's dual-core divergences were the same input race as its late single-core divergence (Phase 2), plus the harness pause crash. Its 6-of-11 crash rate came from pausing, and nothing pauses here.
- The SI method's divergence depends on scheduling. That is why its dual-core runs were sometimes identical (both peers happened to race the same way) and sometimes not.
- **After game set** every pair (and even A against its own recording) diverges in `g_mtRand`, 6-20 frames after game set. That part of the end-of-match sequence depends on timing. It is Phase 5 material.

## Phase 2: the late divergence (frame ~8,450)

**The leading hypothesis was wrong.** The P+ Gecko code handler does not run from the audio hook during a match:
- The vBrawl/P+ hook-type code moves the handler from `AXNextFrame` **during boot** to VBI **after the strap screen** (the spike and research 05 read it the other way around).
- Live, in a match:
  - `0x801E9A2C` (the `blr` of `fn_801E99C4`, called from the VI retrace interrupt) = `b 0x800018A8`, the handler entry;
  - `0x80200984` (`AXNextFrame`) = `blr`;
  - the strap-screen flag `0x80497ED0` = 1.
- The handler therefore runs at the VI retrace, right before the main thread wakes for the frame.

**The real cause: Brawl's pad thread races the main game loop.**

**1. Reproduced on the new build.** The spike's two savestates at frame 8,420 (A and B, `run/qa/gprb/ps2/lockstep-8420-*.sav`), replayed with the recorded inputs, still diverge at game frame 8,455:
- G&W's x is −71.8405 on A and −71.7205 on B;
- action, animation frame, pads (as sampled at frame boundaries) and RNG are equal.

**2. Not the JIT.** The interpreter (`CPUCore = 0`) reproduces it bit for bit.

**3. Instruction trace.** A new interpreter trace (`cpu_trace`) records PC, effective address and the loaded or stored value for every instruction. It covers the main thread, other threads and interrupt context, over game frame 8,455 on both A and B.
- **The first control-flow difference** is a scheduler list iterating different tasks:
  - On B's menu path, the `StLoaderPlayer` tasks were destroyed and recreated, but `StLoaderPokemonSe` survived, so the order differs.
  - This is present in every frame. Relinking B's lists to A's order did not move the divergence, so it is harmless here. The session copies the host's task order at the barrier anyway.
- **With the order equalized, the first relevant difference is input.**
  - G&W's input processing (fighter at 0x812DDD00) copies its controller from a struct at 0x805BC060.
  - That struct is filled from a stack copy of `gfPadStatus` slot 1 (0x805BAD40).
  - Stick X reads 0 on A and 0x7F on B. P+'s stick code (0x8056ED38) turns that into 0.0 against 1.0, so G&W moves 0.12 further on B.
- **Who writes slot 1.** The slots are written only by the **pad thread**:
  - OSThread 0x805BA108;
  - `gfPadSystem::updateLow` → `updateLowGC` 0x80029680-0x800296E8;
  - then P+'s post-processing, which P+ chains in place of `updateLow`'s `blr` and which returns to 0x8002BA84.
- **The race.** The pad thread writes the slots once per frame, at a time that is not tied to the main loop:
  - on B its update for that frame ran *before* the main loop's top;
  - on A it ran just *after* the main thread had copied the slot (record #183,840 against #2,026).
- So the same input sequence reaches the game, but which sample a game frame consumes depends on thread timing, i.e. on the emulated-time phase. That phase differs between machines with different menu histories.
- This explains why the divergence:
  - is rare;
  - lands at a seemingly random frame;
  - changes with the RTC and the menu history;
  - shows no memory precursor at frame boundaries (the spike sampled the slots at frame boundaries, after the pad thread had caught up on both).

**4. Fix: frame-anchored input (`Gprb::Pads`, `GameplayRollback.cpp`).**
- At the top of every main-loop iteration, the slots of the driven ports get that frame's input.
- The new HLE hook at 0x8002BA84 runs right after every pad-thread update (and after P+'s post-processing). It keeps the fresh sample as the local input and puts the frame's slots back.
- So the main thread sees one constant input for the whole frame.
- The harness exposes this as `game_pads`: record, anchor, inject per game frame. The gameplay session feeds GekkoNet's input through the same path.
- **Proof:**
  - with A's per-frame slots injected into B, B matches A through frame 8,600, where it diverged at 8,455 before;
  - over full matches it holds 10 of 10 (Phase 1 table, including the full 8-minute match in single and dual core).

**Also investigated, for the record:**
- Transplanting all of B's differing memory into A's state hangs the game: OS state and hardware state disagree.
- Transplanting only non-OS memory gives a third outcome (neither A nor B).
- Small emulated-time shifts of A (`timing_nudge`, up to 100k cycles) change nothing over 500 frames. Larger ones also move SI latching, so they are not a clean test.
- Code memory and lowmem are equal on A and B at 8,420, except known words (OS current context, `__OSStartTime`, 0x800B9F84).

## Phase 3: region-restricted snapshots and the sync test

### What was built (`dolphin-gprb`)

**`RollbackManager` region mode** (`BeginRegionMode`):
- Saves and loads cover only the 64-byte granules of a region set, with Brawlback's incremental dirty tracking (`DeltaSaveSlot`).
- Dirty granules outside the set are dropped at save time.
- A load restores the set's granules and the main thread's registers, which are taken at the loop top.
- Device, timing, CPU-slice and L1 state are not restored: emulated time keeps running forward through a rollback, as in Slippi.

**Region sets** are data: `Data/Sys/Rollback/gp-v*.json`. Each file's `notes` say what changed and why.
- Heaps are resolved by name from the live heap table at session start, and `rel_data` adds every loaded REL's data and bss.
- `add` and `remove` take static ranges.
- **gp-v8 is the default.**

**The gameplay session** (`Gprb::Session`, `GameplaySession.cpp`):
- It drives Brawl's game loop through the existing loop-top, frame-end and loop-end HLE hooks.
- GekkoNet is used directly; there is no `NetPlayClient`.
- The same machinery runs both:
  - the **sync test**: a GekkoNet stress session, armed by `gprb_synctest`, that starts at `start_frame`;
  - the network session (Phase 4).

**Sync test checks.** Every frame, the state from `distance` frames back is restored and the frames are simulated again. Each frame's checksum is compared with its first run:
- the checksum covers the frame counter, the three RNGs, and per port the fighter's active instance, damage, stocks, x, y and status kind;
- a mismatch is logged per part (`desync_log`);
- optionally (`hash_regions`), every 4 KiB chunk of the region set is hashed and compared too.

### Fixes the sync test forced

Each one is a commit on `gameplay-rollback`.

| Symptom | Cause | Fix |
|---|---|---|
| Resimulated frame one game frame short; RNG different | Brawl's main loop paces `gameProc` by emulated time (`r20` = VI fields elapsed, accumulator at gfApplication+0xFC, 0-3 logic steps per pass). Region mode does not rewind time. | While a session drives the loop, every pass runs exactly one logic step (HLE `GprbPacingElapsedHook` 0x800172D0, `GprbPacingStepsHook` 0x8001730C). Lag slows the game down instead of skipping. |
| Main thread hung in `__fwrite`/`__memrchr` with a trashed stack | gp-v1 includes 0x80493EC0+0x40, which is the C stdio `FILE` table (`__files`). Another thread's `OSReport` print was rolled back under it. | gp-v2 drops it. |
| Corrupted loads, then crashes, in the countdown | The loader thread allocates and loads RNG-chosen Pokémon and Assist Trophy resources into set heaps during the countdown. | Rollback starts at `start_frame` (240, after GO; 120, before GO, since Phase 21). The countdown runs with neutral input and no rollback. After GO, no thread other than the main thread writes the set (all-threads trace of frames 225-240). |
| Dolphin crashed in `LoadIndexedXF` | A resimulated frame's render emitted an indexed XF load from a guest address outside RAM. | `VideoCommon`: such a load reads zeroes. |
| Main thread spinning with interrupts off in `fn_8002C49C` | WiiPad list nodes were restored without their list heads (in System FW), forming a cycle. | gp-v3 dropped WiiPad. gp-v6 restores both halves. |
| Main thread never left `gfTaskScheduler::process` | Tasks live in set heaps but the scheduler's list heads live in System FW. Tasks created or removed in rolled-back frames left a cycle. | gp-v5 adds the scheduler (0x805B8A00+0x140) and AreaManager's links. |
| Desync after the first button presses | (a) Input history (`gfPadSystem` debug/game/menu/merged pads) is outside the set. (b) `updateGame` fills the game pads from a pad queue that the pad thread fills asynchronously. (c) More input state: the controller struct 0x805BC060, the Replay heap, the main thread's stack above the loop (a frame counter at 0x805B50D8), and two areas P+ uses for its own input data outside every heap (0x935F0000, 0x805A7400). | (a) and (c): gp-v4 to gp-v8. (b): while input is anchored, bit 0x08 of `gfPadSystem+0x34` is cleared at every loop top, so the game pads come from the slots. |

**How the input-state rows were found.** `harness/tools/gprb_resimtrace.py` saves a countdown savestate with the JIT. Then, under the interpreter, it records the first run of a desyncing frame and its resimulation (`cpu_trace occurrences=2`, armed after the load) and lists the first loads whose values differ. Each row of the table above came out of one such trace.

**Coverage caveat.** P+ v3.2 has no Pokémon Trainer: Charizard, Squirtle and Ivysaur are standalone characters. Zelda and Sheik are separate characters too, with no transformation. Those two requested cases are covered by the standalone Pokémon and Zelda.

The CSS recipe in `ppharness` cannot reach some icons (Peach) on the current P+ CSS, on any build. The sync test therefore picks Fox and Falco and writes the wanted characters into `gmSelCharData` on the stage select, which is also how a session applies the peer's selection.

### Results: gp-v8 sync test, full matches

Single core, `distance` 2 (every frame: restore the state of 2 frames back, run 1 frame again, then the new frame), both ports driven closed-loop with random macros until game set. Commits `2605f5b123` (gp-v8) and `fb111dc1ba` (session end at game set). Raw: `run/qa/gprb5/b2`, `b3`.

| Scenario (P1, P2, stage, items) | Frames | Rollbacks | GekkoNet checksum mismatches | End |
|---|---|---|---|---|
| Fox, Falco, Battlefield | 5,057 | 5,055 | **0** | game set (stocks) |
| Mario, Marth, Final Destination, **items on** | 17,490 | 17,488 | **0** | game set |
| Ice Climbers, Charizard, Smashville, **items on** | 14,810 | 14,808 | **0** | game set |
| Ice Climbers, Olimar, Pokémon Stadium 2 | 28,793 | 28,791 | **0** | game set (8:00 time-out, all PS2 transformations) |
| Squirtle, Zelda, Smashville | 28,793 | 28,791 | **0** | game set (8:00 time-out) |
| Peach, Game & Watch, Pokémon Stadium 2 | 2,621 | 2,619 | **0** | main thread crashed (see open issues) |

Earlier gp-v8 runs (before the session-end change): Fox/Falco 4,704 frames; Ice Climbers/Olimar 7,273; Squirtle/Zelda 7,638; Ice Climbers/Charizard with items 12,455; Peach/Game & Watch 1,997. All 0 mismatches.

Not a single checksum mismatch in about 150,000 resimulated frames. The checksum covers the frame counter, the three RNGs and, per port, the fighter's instance, damage, stocks, position and action state, so a wrong region set shows up within frames (gp-v3 and gp-v4 did, at the first button press).

**Deeper rollbacks.** `distance` 7 (6 frames resimulated every frame, the full prediction window), gp-v8: Fox/Falco 5,355 frames and Ice Climbers/Charizard with items 11,019 frames, both to game set with **0 mismatches** (`run/qa/gprb5/d7`).

**gp-v9** (gp-v8 plus the camera manager, see Phase 4), `distance` 2, raw `run/qa/gprb5/v9`. All 0 mismatches:
- Fox/Falco: 5,539 frames, to game set.
- Mario/Marth with items: 18,350 frames, to game set.
- Squirtle/Zelda: 28,793 frames, to game set.
- Ice Climbers/Olimar: 21,054 frames, to game set.
- Peach/Game & Watch: 4,257 frames, then a crash (open issues).
- Ice Climbers/Charizard with items: 2,056 frames, then a stall (open issues).

**Dual-core sync test**, Mario/Marth on FD: 21,286 frames, 0 mismatches.

**Region hashes are not a criterion.** With `hash_regions` every 4 KiB chunk of the set is hashed after each save and compared with the frame's first run. In region mode these differ on every frame, while the gameplay checksum never does. `PPR_GPRB_DIFF_FRAME` (byte diff) and a `cpu_trace` of a first run against its resimulation show why:
- The main loop reads `OSGetTick` right after the loop top (`r28`, the frame's start time). Region mode does not rewind time, so the resimulation sees a later tick. P+ code (0x808F3xxx) keeps counters derived from it (0x80B8A2BC: 0x3B against 0x3A), and so does a .sbss sum at 0x805A0368.
- Dead stack below the loop's stack pointer and uninitialised locals (`fn_80116F98` reads a byte at 0x805B4755 before writing it).
- The camera's view matrices (copied into many objects) differed: `gfCameraManager` was outside the set. gp-v9 adds it (Phase 4); with it, frame 10 of a Fox/Falco test differs in 6 spans instead of about 150, all of them tick-derived or dead stack.

None of the remaining ones reaches the fighters, the RNGs or the frame counter in a sync test. The sync test therefore runs with `--no-hash`. This is the price of not rewinding time, the same trade Slippi makes.

### Cost: gp-v8 against whole-machine snapshots

Fox/Falco on Battlefield, `distance` 2, the two runs side by side on the same machine (raw: `run/qa/gprb5/cost`). Both use Brawlback's incremental (dirty-granule) saves.

| | Region | Save, average | Load, average | Load, max |
|---|---|---|---|---|
| gp-v8 | 45.4 MB in 98 ranges | **0.55 ms** | **0.96 ms** | 2.5 ms |
| Whole machine | MEM1 + MEM2 + device state | 0.90 ms | 1.57 ms | 4.7 ms |

The region set is about 40 % cheaper per save and per load. The gain is modest because dirty tracking already skips clean memory. The real gain of region mode is correctness: device, timing and OS state are never rewound.

**Save outliers of 5-17 s** (`save_us_max`) were not save work. They were synchronous log writes: `RollbackManager` logged two INFO lines per frame, and a write stalled when the shared disk was saturated (the other agent's runs showed the same 16.8 s maximum). A WARN with a timing breakdown now reports any save over 100 ms; it never fired. The per-frame lines are DEBUG now (`fb111dc1ba`).

### Phase 26: what a gameplay session sends (2026-10-13)

**Symptom.** The spectating session's uplink test (`harness/tests/test_spectate_safety.py` T1) measured 555-650 kbit/s from one player of a Direct game; `backend-design.md` §2.7 had assumed 10-20 kbit/s per player. At an uplink of 1.25 times that rate the game's own packets queued up to ~100 ms (p99).

**Measured** (`harness/tools/gprb_traffic.py`: `gprb_session.py` through a netsim that classifies every datagram; `typical`, 40 ms round trip, a 1-minute Fox/Falco Battlefield match, per second of the match, UDP/IP headers counted as 28 bytes):

| | joiner's upload | host's upload |
|---|---|---|
| state message (`C:st`, every 50 ms) | 19/s × 434 B: 71 kbit/s | the same as 'F' pieces, 77/s × ~1,045 B: 657 kbit/s |
| GekkoNet inputs | 111/s × 25 B: 47 kbit/s | the same |
| GekkoNet checksum (`SessionHealth`, every frame) | 60/s × 13 B: 20 kbit/s | the same |
| GekkoNet input acks | 60/s × 10 B: 18 kbit/s | the same |
| pings and pongs, GekkoNet's network health | 14/s: 4 kbit/s | the same |
| **total** | **264/s (4.4 a frame), 160 kbit/s** | **323/s (5.4 a frame), 747 kbit/s** |

- **The host's state message kept its sync block and task order all match** (`"sync"`, `"tasks"`, about 5.5 KB, split into 5 datagrams since the fragment fix): 88% of the host's upload. Only joiners at the barrier read them, and the host goes on into the countdown only when every joiner has applied them (`all_applied`). T1's "up" was this direction.
- **The state message went every 50 ms in the match too**, although nothing in it changes there (GekkoNet carries the match; silence in a match is GekkoNet's timeout).
- **Inputs went twice a frame.** `SendInputsToPeer` rebuilt and sent the unacked inputs whenever the peer's ack changed, not only for a new input: the poll at the start of a frame (which receives the peer's ack) sent the remaining inputs, microseconds before the frame's own packet carried them again. No earlier repair: the next packet always follows that closely.
- **One ack per frame received**, one checksum per frame, each its own datagram: at ~10-25 bytes, the 28-byte header cost more than the message.
- The inputs themselves are small (delta + RLE: ~7 bytes for 3.6 frames, the unacked ones at this round trip): bounding the redundancy would save nothing worth having.

**Fix.**
- GekkoNet (`backend.cpp`, `game_session.cpp`): inputs are sent for a new input only (or after the 200 ms retry interval), and one ack per peer per poll, for the newest frame (acks are cumulative and the receiver takes only a newer one). Both are sender-side: older builds read them as before.
- The host's state carries `sync`/`ports`/`tasks` only until the barrier is passed (not from the countdown on). In a running match the 50 ms tick sends the state only when it changed (then twice more, at 50 ms intervals, for loss) or every 500 ms; the steps a peer waits for are still sent at once. Pings once a second in a running match (their round trip is used before the match; the ping line is GekkoNet's).
- `GekkoBatch` + `'B'` datagrams (`PeerData::AppendGekkoBundle`/`SplitGekkoBundle`): what GekkoNet sends to a peer during one frame's calls (network poll, local input, session update, microseconds apart) goes as one datagram: the frame's inputs, the ack of what that poll received, the checksum the previous update queued, a network-health ping now and then. Only to a peer whose state says `"gb": 1`; older builds get 'G' packets, and every build reads 'B'.

**After** (same test; raw `run/qa/traffic/`): **64 datagrams a second each way (1.06 a frame), 45 kbit/s from the joiner and 47 from the host** (most of it the bundle, ~52 bytes, and its header), the state 1.9 a second. Old and new builds together (either one the host): game set, every confirmed checksum equal, the new peer sending 'G' packets to the old one (the new host: 75 kbit/s).

**The countdown (bug report #817, 2026-12-18).** The 500 ms keepalive covered the running match only: in the countdown and at the start barrier the host's state (822 bytes, 2 datagrams) still went every 50 ms, and a countdown wait resent the "cd" message every 10 ms, so a wait sent the other player ~143 datagrams a second, more than twice a match. Three AT&T players (#770, #797, #817) have lines that queue above roughly 100 a second: each wait made the next one longer, their outgoing packets reached the other player up to 3-4 s late, and nearly every game stood still on the "3". Now the countdown and the start barrier send the state as the match does, and "cd" resends go every 50 ms (a new frame's samples still go at once). `test_direct_countdown_on_a_line_that_queues_above_a_packet_rate` (netsim `rate_pps=90`, 4 s queue, one way): HEAD crawled with 3.9 s waits and a 4 s round trip and never started the match; with the change the countdown ran with one 59 ms wait, at most 65 ms of queueing on the line.

**Rollback quality** (1-minute matches, both peers' `gprb net: session` lines; this machine shared with other sessions' Dolphins). Every run: game set, 0 desyncs, every confirmed checksum equal, traces identical through game set. Rollbacks per frame went down on every preset, about halved where there is loss:

| preset | before | after |
|---|---|---|
| `typical` (0.5% loss) | 0.5-2.0% | 0.4-0.9% |
| `bad_wifi` (60 ± 25 ms, 2% loss in bursts of 3 packets), 5 runs each | 10-11% | 5-7% |
| 60 ± 25 ms, 2% independent loss | 11.0% | 6.0% |
| 60 ± 25 ms, the link down 40 ms every 2 s | 10.3-10.8% | 5.6-6.8% |
| `awful` (150 ± 50 ms, 5% loss) | 11.5% | 10.8% |

Waits for the peer are small and noisy on both (7-271 ms a match before, 0-333 after; the 333 ms one with a 420 ms present gap on that PC). `stall_polls` (updates without a frame) rose on `bad_wifi`: netsim's bursts count packets, so at 64 datagrams a second a 3-packet burst takes ~47 ms of everything at once where it took ~11 ms at 264; with loss in time (the outage profile) or independent loss, it did not. Why the rollbacks fell is not proven: candidates are the state message no longer holding `s.mutex` (which `GekkoSend` needs) while it serialized 5.5 KB every 50 ms, and the netsim relay (Python) no longer forwarding 750 kbit/s.

Tests: `GekkoNetTraffic.OneInputsPacketAndOneAckPerFrame` (3 frames of latency each way: the old code sent 1,200 Inputs packets for 600 frames), `GekkoNetTraffic.LostPacketsAreRepairedByTheNextFrame`, `PeerData.GekkoBundles*`, `harness/tests/test_session_traffic.py` (`typical`: at most 1.3 datagrams a frame and 80 kbit/s each way, no 'F' piece and at most 4 state messages a second in the match, no desync).

## Phase 37: the stage reverb in C++ (2026-11-15, GitHub #27)

**Why.** A frame's first, presented run costs about half again its re-runs (FD Mario/Marth: 1.60 against 1.05 ms of game code). Most of the difference is audio, which runs only in presented passes (the audio clock waits in re-runs, Phase 14). The costliest guest function of a presented frame is the stage reverb: Brawl's AUX callback runs the Revolution SDK's AXFX reverb "HI" (with bus in/out) on the CPU, main.dol `0x80202A58`, once per AUX bus every AX frame (96 samples), about 11.6 times per video frame. Per sample and channel it runs a pre-delay, three early taps, three comb filters, two allpass filters, a low-pass with one more allpass, then the crosstalk mix and `fctiwz` back to int. A `blr` there (no reverb) took 0.25 ms off a presented pass.

**Change** (`Core/HLE/HLE_BrawlReverb.cpp`, two hooks in `HLE.cpp`). A Replace hook at `0x80202A58` does the same arithmetic in the same order in C++. Dolphin's JIT computes `fmuls`/`fadds`/`fsubs` in double and rounds to single; for single inputs that is the single-precision operation itself (53 ≥ 2·24 + 2, so the double rounding is innocuous), so plain float arithmetic gives the same bits with the build's `-ffp-contract=off` / `/fp:precise`. `fctiwz` truncates and saturates. The struct's fields are read once, the delay lines are used as big-endian arrays in place, and the writes mark their granules dirty like Dolphin's other writes into guest memory. The guest's own code runs instead when eight instruction words of the function differ from Brawl's (a mod or Gecko code changed it), when any range is outside MEM1/MEM2, two ranges overlap or a position is outside its line, and while a machine session logs or watches writes. Whole-machine sessions (Other Games rooms, `Machine::IsArmed` before the boot) don't get the two hooks at all: a Replace hook changes the emulated timing even when the guest's code then runs (the JIT ends the block at the hook and counts the replaced block's cycles again), so as the issue posted it, a room where one player had the hooks and another didn't desynced from its first frame (vanilla Brawl, 1,696 desyncs in 150 s; without the hooks there, 0 in 13,306 frames). `PPR_REVERB_HLE=0` runs the guest code; `PPR_REVERB_HLE=check` runs the guest code and compares it on every call with this code run on copies of the memory (a hook at the function's `blr`), logging `reverb hle check:` lines.

**Results.** Per call (timed in-process): guest code 20.0 µs, C++ 6.1 µs. `gprb_mispredict.py` FD Mario/Marth recording, 6 interleaved rounds: a presented pass 1904 → 1739 µs (−8.5%, 6/6), every frame, rollback or not.

**Review (2026-11-02).** Per call, guest code or C++ picked at random per call in one process: Windows 14.4-15.2 against 5.7-6.2 µs (FD), Mac M4 11.5 against 2.5 µs; about 10 calls per presented frame on stages with two AUX buses, 5 with one. The C++ matches the disassembly operation for operation (`fmuls`/`fadds`/`fsubs` only, no fused ops); the game runs with FPSCR.NI set, and the C++ runs under the same host FP mode as the JIT on x64 and ARM64. The loop gives the same bits with MSVC (SSE2 and AVX2), gcc and clang with the build's flags, also into the denormal range with flush-to-zero on or off (gcc's default `-ffp-contract=fast` does not). Check mode: 16 Windows stage fixtures (~220,000 calls) and FD and PS2 on the Mac (316,000 calls), 0 differing words. A P+ session with one player on the C++ and one without the hooks: 3 matches, 20,802 checksums, 0 mismatches.

**Checks.** `PPR_REVERB_HLE=check` on all 17 stage fixtures (`gprb_mispredict.py`, 2,400 frames each, 12,000-26,000 calls per stage): 0 differing words. Gameplay traces equal to the reference in every run. Bus in/out never occurred in these matches; that path is the same arithmetic on two more buffers.

## Open issues (Phase 3)

See [Open issues](#open-issues) at the end: Peach crashes (an article outside the set), and the main-thread stalls.

## Phase 4: two independently booted instances in one session

### How a session starts (`Gprb::Session`, network mode)

1. Both instances boot alone and reach the character select by different menu paths. B picks and drops other characters, backs out to the main menu, opens Rules, comes back, picks in the other order and lingers on the stage select.
2. On the CSS: `gprb_connect` (A hosts, B joins, through a `ppharness.netsim` proxy). They exchange state over UDP (JSON control messages, ping/RTT, and GekkoNet packets on the same socket). A control message whose packet would be over 1200 bytes goes as 'F' pieces of at most 1200 bytes (`PeerData::ControlDatagrams`, put back together by `ControlReassembler`): a larger UDP datagram travels as IP fragments, and some routers, CGNATs and ISPs drop them. The host's state at the barrier (sync block and task order, about 5.5 KB) never reached such a joiner, which dropped the host after 7.2 s of silence; every game that player joined froze 15 s at the barrier and ended "peer timed out" (prod 2026-10-13). dolphin.log says `gprb: our state message is N bytes: sent as K datagrams of at most 1200` once a session. Harness: netsim's `max_datagram` (1472, a 1500-byte MTU's unfragmented payload), `test_online_game.py::test_direct_match_on_a_path_that_drops_ip_fragments`. A copy of the state message whose text has not changed keeps its id and starts one piece further on, so the receiver puts it together from the pieces of several copies (the reassembler always kept the pieces of one id; only the sender changed, so older joiners get it too). Before, every copy had its own id and was lost with any of its pieces: on a path that passes only the first one or two datagrams of a back-to-back burst, no copy of the host's 4-6 piece state at the barrier arrived whole, and the joiner dropped the host 7.2 s after the host got there (bug report #336, 2026-11-24: one player's hosted games against far players, all of them, while the games they joined worked). Harness: netsim's `train_pass`, `test_online_game.py::test_direct_match_on_a_path_that_passes_only_two_datagrams_of_a_burst`. Between builds whose state says they take them (`"sp"`, bug report #574, 2026-12-10), control messages go in datagrams of at most 548 bytes (`PeerData::SMALL_DATAGRAM`: 576, the datagram every IPv4 path carries whole, less the IP and UDP headers); older builds get and send the 1200-byte ones, and the reassembler takes either size. A Linux host in Australia lost every game it hosted against a joiner in the UK (370 ms) at the barrier: none of its 1200-byte pieces came through, nor its larger single messages on the stage select, while its pings and the joiner's packets did, and the joiner dropped it 7.2 s later. The line that drops a silent player (`gprb: nothing from P<n> for <ms> ms (...)`) now says what came from it meanwhile: its datagrams, the pieces of split messages and the largest, the unfinished message's pieces, and packets from addresses no player's. Harness: netsim's `max_datagram` 1150 reproduces the report (the joiner never reaches the barrier, both drop each other after 7.2 s); with small pieces a 576-byte path plays.
3. `gprb_set_selections` exchanges the selections. Each instance drives its own CSS/SSS to the agreed match. The sync test's `gmSelCharData` write is the fallback for icons the CSS recipe cannot reach. At its first pass through `scMelee` the joiner takes the host's `gmGlobalModeMelee` init block (stage, rules, stage variant), waiting for it if needed.
4. **First pass through `scMelee`:** both seed the three RNGs from `MatchSeeds(session seed, match index)` and the object serial counter from 0x10000, before anything RNG-dependent loads. The "object serial counter" (0x8059C668) is gfTask's id counter (`TaskIdCounter`: every gfTask takes the next id, and `gfTask::getTask(id)` returns the first task in the scheduler's lists with that id). Writing it back hands out ids again, and a task made in an earlier match and never freed keeps its id: `stAreaManager` is made in the first match after the reset (0x10015 on Battlefield) and lives on. In the next match the stage's `grFinalMainBg` got 0x10015 too, found as `stAreaManager`. When the object given such an id hits someone, the game's team check (sora_melee `fn_27_10F4E0`, from the attack event) does `dynamic_cast<StageObject&>(*gfTask::getTask(attacker))`, which throws `std::bad_cast`. Nothing catches it: terminate, abort, `exit`, `PPCHalt`, and the game is frozen for good on that one machine (bug report #627, 2026-12-11: a 4-player room's game 12 on Bowser's Castle L, frame 655, main thread at `PPCHalt` 0x801D50AC with `exit` in lr; the other three played on). Which object gets the kept id depends on the stage and on when that machine first made `stAreaManager`, so it hits one player rarely. So the counter's reset at the match start (live and in a replay) is followed by `MoveTaskIdsOutOf`: a live task whose id the counter will hand out again gets an id of its own from 0x7FFF0000 up (`gprb: N live task(s) held ids the task id counter (...) gives out again, moved ...`). At the barrier no task is moved. `stAreaManager` takes an id in a machine's first match only, so there the match's later objects have ids one higher than in every other match, and the last of them can have the id the host's (or the recorded) counter hands out next. An attack keeps a copy of its owner's id, so moving that object made its hits find another task and do nothing: Halberd's claw hit both players in game 15 of a set and nobody in the replay (bug report #1064, 2026-12-25, vBrawl). `WriteSyncBlock` now lets the counter go on above this match's own ids instead (`TaskIdCounterFrom`; `gprb: the task id counter goes on from ...`), so ids after the barrier may be one apart between peers, as the ones before it already were.
5. **Barrier at the first simulation frame:**
   - Both compare a hash of the match setup (rules block; per player the character, state, stocks and costume).
   - The joiner copies the host's sync block (`g_GameFrame`, the gfApplication counter, the RNGs, the serial counter).
   - The joiner relinks its gfTaskScheduler lists into the host's order: task order follows menu history.
   - While either barrier waits, every 5 s the log says what each other player has reported (`gprb: 5 s at the barrier ...`: heard how long ago, at_s, applied, at_start, go, setup hash, and the host's init block, sync block, ports and task order); each player's step is logged as it arrives (`P2 is at the barrier`, `P2 applied the host's sync block`, `P2 is at the start barrier`). A session that gives up (a failed check, a timeout) tells the others with a `leave` carrying why, and tells its game as a disconnect (Phase 7, "How a real session runs now", item 6), and a state message over the 16 KiB the others accept is logged on both sides.
6. The countdown runs without rollback and with neutral input.
7. **Start barrier at `start_frame` (240, after GO; 120, in the countdown, since Phase 21):**
   - Both create the GekkoNet game session (each with its own input delay, see below; prediction window 7) and complete its handshake.
   - The host sends "go" and starts RTT/2 later; the joiner starts on "go".
8. The match runs under rollback with gp-v9 region snapshots (gp-v8 until `fe35002ead`). Each instance plays only its local port.
9. The session ends `MAX_ROLLBACK_FRAMES + 12` frames after game set, on the same frame on both. The connection stays up for the next match.

**Fix needed on the way** (`a3b61add52`): GekkoNet sends its sync requests from `gekko_update_session`, not from its network poll. The start barrier only polled, so the handshake never happened (both timed out after 60 s). The barrier now updates without local input until the session has started. It keeps that update's events (frame 0's save and advance) for the first `RunFrame`.

### Results

Fox (A, port 1) against Falco (B, port 2) on Battlefield. Each side plays random macros closed-loop on its own possibly-speculative state, until game set by stocks. Compared afterwards:
- **confirmed checksums:** `gprb_checksums`, every frame both have confirmed, minus a 16-frame margin;
- **per-frame traces:** `frame_trace` (RNGs, fighters, game set).

Raw: `run/qa/gprb5/s2/matrix.json` (commit `a3b61add52`).

| Preset | CPU | Frames | Rollbacks (A, B) | Deepest | Confirmed checksums | Traces |
|---|---|---|---|---|---|---|
| lan (1 ms) | single | 3,250 | 0, 1 | 2 | 3,235 compared, **0 mismatches** | identical through game set (3,475 frames) |
| lan | dual | 4,901 | 0, 0 | 0 | 4,886, **0** | identical (5,126) |
| typical (40 ms, ±8, 0.5 % loss) | single | 3,419 | 49, 41 | 7 | 3,404, **0** | identical (3,644) |
| typical | dual | 4,799 | 205, 229 | 7 | 4,784, **0** | identical (5,024) |
| bad_wifi (60 ms, ±25, 2 % burst loss) | single | 3,908 | 413, 421 | 5 | 3,893, **0** | identical (4,133) |
| bad_wifi | dual | 4,857 | 485, 485 | 5 | 4,842, **0** | identical (5,082) |

Every run ended on both sides with `game set` on the same session frame. Both instances then showed the results screen with the same RNG state.

**Save and load cost in sessions:** save 0.6-0.8 ms on average, load 0.8-1.4 ms.

**Again on the final build** (`fe35002ead`: gp-v9, the online merge, 3-minute limit; raw `run/qa/gprb5/final`). All six identical through game set:

| Preset | Single core | Dual core |
|---|---|---|
| lan | 4,130 frames, 0 mismatches | 2,409, 0 |
| typical | 5,108, 0 (48, 46 rollbacks) | 6,422, 0 (372, 205) |
| bad_wifi | 1,760, 0 (165, 183) | 1,961, 0 (188, 201) |

**Rollback counts are low.** The random macros hold inputs for many frames, so most predictions ("same as last frame") are right. The deepest rollback reaches the prediction window (7) under `typical`. The sync test covers rollback depth separately, every frame.

### Consecutive matches on one connection

`gprb_session.py --matches N`: after game set, both confirm the results screen (`results_to_css`). On the CSS they drop the old tokens and pick the next match: Mario/Marth on Final Destination, then Falco/Fox on Smashville. `--minutes 2` writes a 2-minute limit on both CSSs so that matches end sooner. Raw: `run/qa/gprb5/s3`, `s4`, `s6`, `s9`.

**Single core: three matches in a row, all identical** (`ee7a1273cb`, gp-v9, `run/qa/gprb5/s9`):

| Match | Frames | Rollbacks | Confirmed checksums | Traces |
|---|---|---|---|---|
| Fox/Falco, Battlefield | 5,612 | 78, 84 | 5,597, **0 mismatches** | identical through game set |
| Mario/Marth, Final Destination | 7,193 | 70, 68 | 7,178, **0** | identical through game set |
| Falco/Fox, Smashville | 5,943 | 68, 68 | 5,928, **0** | identical through game set |

Earlier single-core sessions, all 0 mismatches:
- Mario/Marth as the second match: 28,793 frames (the 8:00 time-out), 9,790 frames, and 20,421 frames.

**Two fixes this needed:**
- **The next match's RNG seed was written too early** (`f8156f2735`). After the session ended at game set the scene was still `scMelee`, so the "first pass through the match scene" seeded the RNGs again inside the old match's last frames. The next match is now armed only after the scene has been left.
- **Smashville's stage variant differs between machines** (`ee7a1273cb`). The third match never started: the barrier's setup check stopped it. The logged setup keys differed in one byte of the `gmGlobalModeMelee` init block (stage 0x21, variant 06 against 03). The stage select fills that byte from the console clock (Smashville's lighting), and the two instances run with different RTCs, as two players' consoles would.
  - The fix: the joiner now takes the host's init block at its first pass through `scMelee`, before the match loads, and waits for it if needed.
  - The joiner logged `took the host's match init block (…0300… -> …0600…)`, and the Smashville match then ran identically.
  - **Until 2026-10-12 the host's init block outlived its session.** It is tagged with the match index, which starts at 0 in every session. A host whose last set ended in its first game (the opponent dropped) still sent that block as match 0 in the next session, and a joiner that reached the match first took it: another stage, so it kept its own variant and the barrier failed (GALA against POCH in Ranked, 22:05 Pacific against 01:05 Eastern: 03 against 06). `Connect` now clears it. Test: `test_online_ranked.py::test_ranked_after_a_set_cut_short` (the host made late by `PPR_GPRB_TEST_HOST_START_DELAY_MS`, the two clocks 3 hours apart).
  - **Until 2026-11-07 Mushroomy Kingdom (stage 0x5) failed about half its starts** (bug report #252 and the logs of #242/#245: "init block +0x14 01, peer 00", Unranked game 1 from the server list). Its substage (World 1-1 or 1-2) is not the stage select's: P+'s hook at the stage file's load (sora_melee `0x80949C20`, `Project+/StageFiles.asm`) draws it with `randi` once per stage (its STEX operation 01, range 2), keeps the pick at `0x8053EF82` (STEX - 0x7E, 0xFF until then) and writes it into the init block at every load of the stage's file. That load can run before the match start seeds the RNGs (on the joiner it came 3 s before), so each machine drew its own, and the joiner's next load wrote its own pick back over the host's it had taken. Now an HLE hook at that address (`OnStageFileLoad`) writes the agreed substage into P+'s pick before P+ reads it, for any stage whose STEX picks at random (not kept, not dual-loading, operation not 0 / 0xFF, range > 0, the STEX loaded for the match's stage): in a session from the session seed and the match index, in playback the recorded one. The match start (both roles, after the joiner's merge) and the stage's construction then make the init block say the substage that was loaded (`PinSubstage`; log `gprb: stage substage NN (picked ..., init block ...)`).

### Dual core: rollback sessions diverge on some content (resolved in Phase 6)

**Resolved:** the cause was not dual core but the ground-collision list heads outside the set (gp-v11, see [Phase 6](#the-dual-core-divergence-ground-collision-list-heads-gp-v11)). The investigation as it stood:

Dual-core sessions of Fox/Falco on Battlefield are identical (the table above, and 4 more). **Mario/Marth on Final Destination diverged in 6 of 7 dual-core sessions** under `typical`, also as the first match of a session. So it is the content, not the match index. The divergence came anywhere from game frame 797 to 7,245.

**Controls:**

| Run | Result |
|---|---|
| The same matchup, dual core, `lan` with delay 6 (0 rollbacks) | 10,778 frames, identical |
| Dual-core sync test, every frame rolled back with identical input (`fd-mario-marth`, `distance` 2) | 21,286 frames, 0 mismatches |
| Single-core sessions of the same matchup (5 runs, 70-312 rollbacks) | all identical |

So it takes **dual core plus rollbacks with corrected input**. The sync test cannot see this class: it resimulates with the same input.

**What diverges.** `PPR_GPRB_RNG_LOG` patches `mtRand::generate` and logs every call with 8 stack levels. Comparing the newest pass of every frame on both peers (`harness/tools/gprb_rngcmp.py`), the first differing frame always has the same shape:
- One peer makes 6 extra `randf` calls: position and direction jitter in `fn_807A3338` (sora_melee).
- The chain is `interpretCmd__16acCmdInterpreter` → `0x8077B2C0` (the generic command dispatch) → `0x807A6294` → `0x807A3324` → `fn_807A3338`, i.e. a fighter **effect command** spawning a graphic effect with random offsets from the gameplay RNG.
- The fighters' state is still identical at that frame. On the other peer the command did not run at all in that frame (`PPR_GPRB_PROBE=0x807a3338` shows the call on one side only).
- The fighters then diverge 20-30 frames later.

**First suspect, found on the way: the camera** (gp-v9, `ee7a1273cb`).
- `gfCameraManager` (0x805B6D20+0x740) lives in System FW, outside the set, so a resimulated frame started from the newer camera.
- With it in the set, a resimulated frame's region set differs from the first run only in tick-derived values and dead stack. Before, it differed in about 150 32-byte spans (all the view matrices); after, in 6.
- But the dual-core divergence remained (gp-v9: game frame 1,884; then 1,478; one clean run of 10,778 frames).

**What decides whether the effect command runs is still unknown.** Leads:
- **State left behind by a mispredicted run.** A non-set address the command interpreter or effect system reads. `harness/tools/gprb_changed_mem.py` lists memory outside the set that changes per frame. Candidates: the Tmp heap (gameplay code writes 0x8105C32D per frame), P+ code-embedded variables in REL `.text` (0x8076C988/0x8076C9A4, 0x8069B868 toggled by Gecko codes every frame, as 0x807824D4 already is), and .sbss beyond the set's granules (0x805A0800-0x805A0D30).
- **Gecko codes run at VBI, in the middle of resimulated passes.** Their writes into code and data then land at a different point of the frame than in the first run. In dual core that point moves with the GPU timing.
- **The next step:** a "misprediction sync test". It runs each frame first with perturbed input, then rolls back and runs the true input, and compares against a reference without rollback. That would reproduce this in one instance.

### Online hand-off (`Online::Session` → `Gprb::Session`)

`rollback-fixes` (`d36794a6e1`, the online client) is merged into `gameplay-rollback` (`ecbd88b92e`). `Gprb::GameplayOnlineBackend` (`Core/Rollback/GameplayOnlineBackend.cpp`) implements `Online::SessionBackend` as `docs/backend-design.md` 5.5 describes:
- `link.Release()`, then `Gprb::Session::Connect` on the punched port. The host is the decider; the peer is the address the P2P connection came up with (`connected[0]`). Then `SetSelections(selections)`.
- The harness picks it per search: `mm_search_direct … backend="gameplay"`, with optional `delay`, `region_set` and `dedupe_resim_sounds` (on by default).
- **Input delay:** each player sets the delay of their own inputs, as Slippi's delay frames: the launcher's Input Delay setting, Dolphin.ini `[Online] InputDelay`: a profile (0 Normal, the default; -1 Aggressive; -2 Smooth) or 1-9 frames, or -3 for 0 frames (0 being Normal) (the launcher: an Automatic / Fixed switch, Automatic offering the three profiles and Fixed 1-4 frames, 2026-10-23; since 2026-11-02 a slider for each, Automatic's three stops and Fixed's 0-8 frames, the setting changing when the slider is let go). A number of frames applies in every mode since 2026-10-23 (a player's delay costs only their own screen); from 2026-10-22 until then it applied in Direct and rooms only, and Ranked and Unranked played Normal for it. A profile is picked when the game's GekkoNet session starts, from the control channel's round trip (pings every 200 ms, smoothed) plus one frame, which is GekkoNet's ping in the game (it reads packets and answers pings once per frame on each side; prod games read 90 ms before the game and 103-125 ms in it), from this machine's own round trip, and each player plays their own profile ("Delay profiles" below; until 2026-10-22 every player of a match played the same one). Normal is 1 frame below 90 ms, 2 below 140 ms, 3 below 190 ms, else 4, and never less than Aggressive (`Gprb::Session::AutoInputDelay`, `ProfileInputDelay`, `GameRoundTrip`; 100/150/200 ms from 2026-10-10 to 2026-10-16, lowered after Phase 28; until 2026-10-10 it was 2 below 70 ms, 3 below 150 ms, else 4, and the frame was not added in 0.1.46 and earlier). It stays for the game unless a player changes their setting mid-game. A player's delay smooths their own screen: they run that many frames behind a player with less, and each screen rolls back about one-way latency minus its own delay (until 2026-10-22, the other player's; "A player's own delay smooths their own screen" below). The harness `delay` option overrides the setting. `gprb_status` reports it as `input_delay`, with `delay_profile`; dolphin.log has `gprb: input delay N (auto|set, round trip M ms, in game G ms), controller ..., profile P`. A modified client can always run its own inputs at less delay; nothing checks the other player's.

The three requirements:
1. **The host also sends first:** with matchmaking the host knows the guest's address and sends control packets to it from the start. The guest's first packet confirms or corrects the address.
2. **Timeout `Online::PeerSilenceTimeoutMs(delay)`** (7.2 s at delay 2), for GekkoNet in a match and for the session's own silence check on the CSS and in the countdown.
3. **Leaving notifies the peer at once:** `Stop()` sends a `leave` control message three times. The peer ends its session; in a match this happens on the CPU thread at the next loop top. `gprb_status` then reports `disconnected: true`, the flag the game will read (5.6).

`Stop()` now also ends the countdown and start-barrier phases; before, it left region mode on.

**Verified end to end** with our accounts/mm servers and a portable Postgres (`harness/tools/gprb_online.py`, raw `run/qa/gprb5/online`). Both instances boot P+ independently, log in from `user.json`, reach the CSS, and run a Direct search for each other with `backend="gameplay"`:

| Case | Result |
|---|---|
| Matchmaking to session connected | 0.6 s |
| Fox/Falco match under gameplay rollback | 3,531 confirmed frames, **0 mismatches**; traces identical through game set |
| Guest leaves on the CSS (`mm_cancel`) | host `ended`, `peer left`, `disconnected`: seen within one 20 ms poll |
| Guest leaves during the next match | host's match ended within **16 ms** (`end_reason: peer left`) |
| Guest frozen for 6 s in a match | stays in (`running`, not disconnected), the match goes on |
| Guest frozen until dropped | host dropped it after **7.22 s** (`peer timed out`) |

**Fix needed on the way** (`fe35002ead`): GekkoNet reports a dropped peer once. When that update ran inside the session's host wait, the event was lost and the host waited forever. It now sets `peer_left`, which ends the session at the next loop top.

**Not done:**
- No `Online::SessionBackend` is registered by default outside the harness: DolphinNoGUI registers the netplay backend, and `backend="gameplay"` switches.
- The game-side reaction (the DISCONNECTED text, the end without "GAME!", back to the CSS) is the in-game UI of 5.6. After a drop, the host's match goes on locally until that exists.
- The frozen guest only notices on its own GekkoNet timeout after it resumes.

## Phase 5: sound and the match end

### Match end and the way back to the CSS

- **The session ends at game set** (`fb111dc1ba`): `MAX_ROLLBACK_FRAMES + 12` frames after the first frame that shows game set, past the deepest rollback. A rollback that undoes the game set resets it.
  - Both peers end on the same session frame: in every session, `game_set_frame` and the end frame were equal on both sides.
  - The post-game-set divergence of Phase 1 (`g_mtRand` 6-20 frames after game set) no longer matters: the result is fixed at game set, and from then on each instance runs alone.
  - Both instances reached `scVsResult`; in the `lan` run, even with equal RNG state.
- **Results to the CSS and the next match:** `results_to_css` on both, then the next match on the same connection. Three consecutive matches are identical in single core (Phase 4). The fixes needed were the next-match guard and the init block.
- The sync test also ends at game set now: every sync test that reached game set ended there (`end_reason: game set`).

### Sound

Brawl's sound system is not rolled back: the Sound heap and the AX state are outside the set on purpose. What a resimulated pass does with a sound start is selectable. `Gprb::Session::OnSoundAlloc` runs at the three allocation call sites of `detail_SetupSound`, where `r8` is the sound id.

| Mode | A resimulated pass | Cost |
|---|---|---|
| `play` (the session default; the online backend's default is `dedupe`) | starts the sound again | every rollback plays the rolled-back frames' sounds twice |
| `suppress_resim_sounds` | gets "no channel" for every sound (Brawlback's approach) | sounds that only the corrected input starts are lost |
| `dedupe_resim_sounds` (Slippi-style bookkeeping) | does not start a sound (by id) that an earlier run of the same frame already started; does start sounds that only the corrected input causes | a sound started by a mispredicted run and not by the corrected one plays on |

**Gameplay is unaffected in all three modes.** Sync tests at `distance` 7 (6 frames resimulated every frame):

| Mode | Scenario | Frames | Mismatches | Sound allocations in resimulated passes |
|---|---|---|---|---|
| play | Fox/Falco | 5,355 | 0 | not suppressed |
| play | Ice Climbers/Charizard, items | 11,019 | 0 | not suppressed |
| suppress | Fox/Falco | 3,023 | 0 | 2,418 of 2,418 suppressed |
| suppress | Ice Climbers/Charizard, items | 12,914 | 0 | all suppressed |
| dedupe | Fox/Falco | 6,172 | 0 | 5,232 of 5,232 deduplicated |
| dedupe | Mario/Marth, items | 25,954 | 0 | 22,057 of 22,061 deduplicated |

In a sync test the input never changes, so dedupe suppresses nearly everything.

Stopping mispredicted sounds and re-attaching the game's handles: done in Phase 6 ([Sound: stop and re-attach](#sound-stop-and-re-attach-slippi-style-bookkeeping)).

## Phase 6: the FIFO tail, the slow manager, the ground-collision lists, sound bookkeeping

Commits `e8c3bc2000` (gp-v10, FIFO tail), `980673530a` (replays, diagnostics, sound bookkeeping), `fade07580e` (merge of `rollback-fixes`), `e7b2076039` (gp-v11 as the default, `no_rollback`), `d31f69fc54` (sound bookkeeping by default in sessions), `b79fe057cf` (gp-v12 as the default). Builds used for the runs: `run/bin/gprbw-p` (`980673530a` plus the full dumps), `gprbw-s` (`e7b2076039`), `gprbw-t` (`d31f69fc54`), `gprbw-v`/`gprbw-w` (`b79fe057cf`). Raw results: `run/qa/gprbw/`.

### New tools

| Tool / command | What it does |
|---|---|
| `PPR_GPRB_PASS_LOG` / `gprb_session.py --pass-log DIR --save-countdown DIR` | Every GekkoNet update of a network session (load depth, initial save, every pass's frame, save flag and input slots), per peer and run, plus each peer's countdown savestate. |
| `gprb_mispredict.py run --state <peer's countdown save> --modes replay=<pass log>` | Runs that peer's whole session again in one instance, exactly: same loads, same passes, same inputs. Also in dual core: the replays' traces equal the real peers' traces frame for frame, and two replays of one log have byte-identical MEM1 and MEM2 at every dumped frame. |
| `gprb_passlog.py` | `show` the updates around a frame; make variants of a log: `fix` (mispredicted passes get the final input, rollbacks stay), `norb` (an update neither loads nor resimulates), `flat` (no rollbacks at all: the session's ground truth). |
| `PPR_GPRB_DUMP_FRAMES` + `PPR_GPRB_DUMP_DIR` (+ `PPR_GPRB_DUMP_FULL=1`) | The region set (and with `FULL` all of MEM1 and MEM2) at every save of the chosen session frames. |
| `gprb_memdiff.py` | `diff`: granules that differ between two runs' dumps, outside (or inside) the set; `dol`: the DOL data objects (symbols.txt) behind them; `scan`: DOL words outside the set that point into the set's heaps and change during a match (global list heads whose nodes are rolled back). |
| `gprb_mispredict.py` `ref` / `mp` modes, `gprb_synctest` `inject_input`, `mispredict_ports/offset/every` | Sync test with recorded input; misprediction sync test (the first run of every frame gets another frame's input). |
| `gprb_samples` (`gprb_session.py --sample-every`) | Chunk hashes of the region set every N confirmed frames, compared between peers. |
| `PPR_GPRB_CENSUS=1` + `gprb_census` | Every granule outside the set written during the match. |
| `gpu_state` | CP FIFO, PI FIFO, PE control, interrupt cause/mask, deterministic-GPU flag. |
| `gprb_sound_state` | The sound archive player's allocated sounds: id, general handle, owned or orphaned, duplicate ids. |
| `gprb_hang.py` | `cdb` stacks of every thread of a hung instance (the tools call it on harness time-outs). |

### The GX FIFO ring tail: the draw-done hangs and the Peach article crash

**Root cause.** Region-mode loads restore whole 64-byte granules, and a range that starts or ends inside a granule takes the rest of it along. The System heap starts at 0x80611F60. The granule 0x80611F40-0x80611F80 also holds the last 32 bytes of the GX FIFO ring: `gpu_state` in a match shows CP FIFO base 0x805D1E60 and end 0x80611F40 (the RenderFifo heap, outside the set). Every time the CPU wrote that 32-byte block (the ring wraps every few frames), the next save captured it with the System heap's first bytes, and a load wrote the stale commands back. When the command processor had not yet read the block, the GPU ran stale or half-overwritten commands:
- a lost draw-done (PE finish) command: the main thread waits forever in `GXWaitDrawDone` (`fn_801F0A30`, called from `fn_80023AE4`, the frame's render start, which waits for the previous frame's `GXSetDrawDone`). That is the hang of open issue 3.
- extra or missing draw-done interrupts. The draw-done callback (0x80023DD4 → `moMeleeDrawDownCallback`) drives `soDisposeInstanceManager::notifyDrawDone`, which frees the instances (fighters' articles among them) disposed in earlier frames. Freed at the wrong time, a Peach article was gone while her fighter state still referred to it: the burst of `存在しないArticleへのchangeMotion命令です` and the crash of open issue 2. (This chain is inferred from the code and from the fix; the crash itself was not traced instruction by instruction.)
- garbage commands on the GPU thread: indexed-XF loads from addresses outside RAM (the Phase 3 `LoadIndexedXF` crash, seen twice more this round in dual-core sessions).

**Evidence.**
- Loads now count how often excluded bytes differed from the snapshot, i.e. how often the old code would have written different bytes: in a Peach sync test 2,288 of 13,453 loads for 0x80611F40 (17 %), and 732 of 1,818 in a dual-core misprediction test. No other granule shared with non-gameplay memory changed during a match.
- Before: Peach crashed in 4 of 5 sync tests (2,600-7,500 frames); 2-3 of about 20 long sync tests hung in `GXWaitDrawDone`.
- After (gp-v10/gp-v11, sync tests to game set, single core, `distance` 2): Peach/Game & Watch on PS2 21,191, 21,347 and 25,939 frames, 0 mismatches, no crash; Peach/Game & Watch on Smashville 15,674. The other article users: Link/Snake (bombs, grenades) 28,729 and 28,299 (gp-v11), Toon Link/Diddy (bombs, bananas) 20,493 and 26,034 (gp-v11), R.O.B./Olimar (gyro, Pikmin) 28,793. Every one reached game set. No hang in the 20 long sync tests and the 16 dual-core sessions run since (below).

**Fix (`e8c3bc2000`).** Region sets have an `exclude` list: bytes a load never writes, even inside a granule the set touches; those granules are restored byte by byte, all others whole. gp-v10 excludes 0x80611F40+0x20. A first version restored every partly covered granule byte by byte; that dropped DOL gameplay globals sharing granules with the `dolw-g1` ranges (Peach: 12 desyncs), so only the FIFO tail is excluded.

### The global slow-motion manager (gp-v10)

The first gp-v10 sync test of Ice Climbers/Charizard with items desynced. A slow-motion request made by a run that was rolled back stayed active: `gfSlowManager` lives in DOL .bss/.sbss/.sdata, outside the set. gp-v10 adds the requests (0x804953B0+0x20), `s_needsUpdate` (.sbss 0x805A0080) and `s_maxSlowRate` (.sdata 0x8059C690). With all three: 14,805 frames, 0 mismatches.

### The dual-core divergence: ground-collision list heads (gp-v11)

**It is not dual-core specific.** A single-core Mario/Marth FD session diverged too (980/927 rollbacks, game frame ~19,100), with the same first difference (one peer's effect command draws 6 `randf`). Dual core only has more rollbacks. Not the input (both peers' confirmed pads are identical), not the sound mode (play, suppress and dedupe all diverge), not GPU timing, not harness polling. Misprediction sync tests on one instance seemed clean, but only because their reference was itself a sync test with the same fault (see the ground truth below).

**Reproduction.** The pass log and countdown savestate of each peer of a diverged dual-core session (Mario/Marth FD, `typical`, run `s7` 1: the traces diverge at game frame 6,661 = session frame 6,421) replay that peer's session exactly: replay host = real host, replay join = real join, and the two replays diverge at the same frame. Variants of the logs (`gprb_passlog.py`) then show which rollback matters:

| Replay | vs the other peer | vs ground truth (`flat`) |
|---|---|---|
| join as recorded (misprediction at 6,399, 1-frame rollback) | diverges at 6,661 | identical |
| join without that misprediction / without that rollback | diverges at 6,661 | identical |
| host as recorded (mispredictions at 6,413-6,414, 2-frame rollback at 6,415) | diverges at 6,661 | diverges at 6,661 |
| host, rollback kept but **input corrected** (`fix`) | diverges | diverges |
| host **without that rollback** (`norb`) | identical | identical |

So the host's rollback at 6,415 changed the outcome even when it resimulated with the input the first run already had. Whole-memory dumps of the `fix` and `norb` replays (`gprb_memdiff.py`) are identical up to 6,412. At 6,415 the set differs only in Mario's instance heap, in the links of two list nodes; outside the set in the list head `lbl_8049E594` (.bss, `{count, sentinel next, sentinel prev}`), count 4 against 3.

**Mechanism.** `lbl_8049E594` and its neighbours (`lbl_8049E570`, `g_grCollisionList` 0x8049E57C, `lbl_8049E588`) are intrusive lists of ground-collision objects (`fn_80133C1C` links, `fn_80133C78`/`fn_80133B98` unlink; `fn_80112AD4`/`fn_80112B7C` iterate and update each object). The objects live in the fighters' instance heaps (in the set); the list heads did not. When a frame that creates (or destroys) such an object is rolled back, the load restores the objects and their neighbours' links but leaves the head's count and sentinel links as the discarded run left them. The resimulation creates the object again at the same address and links it after `sentinel.prev`, which is the object itself: it ends up linked to itself, and iteration from the sentinel skips it. That peer then stops updating that collision object, and gameplay differs some frames later (here the first visible difference was again an effect command's `randf`). The sync test's own check cannot see it: both runs of every frame start from the same corrupted list.

**Fix (gp-v11, `e7b2076039`).** gp-v10 plus 0x8049E570+0x30 (the four ground-collision list heads). `gprb_memdiff.py scan` over a whole match (7 dumps from game frame 100 to 8,900) finds one more DOL object outside the set that points into the set's heaps and changes: the last 0x14-byte record of the array at 0x8049EDE0 (`lbl_8049EDD8`, entries pointing into the Effect heap), half covered by `dolw-g1`; gp-v11 adds 0x8049EE40+0x20. (The other hits are thread stacks and contexts, AX/DSP buffers, GX display lists and `gfSceneRoot`/`gfKeepFrameBuffer`.) gp-v11 is the default region set of sync tests, sessions and the online backend.

**The sync test against the ground truth.** The new sync-test option `no_rollback` runs the same session machinery but simulates every frame exactly once (`gprb_mispredict.py --no-rollback`): the game as it would run without rollback. Every rolled-back run with the same recorded input must end with the same per-frame trace.

| Recorded input | Run | gp-v10 | gp-v11 |
|---|---|---|---|
| Mario/Marth FD, dual core, `distance` 4 | sync test (`ref`) | **differs from frame 312** (RNG; fighters from 368) | identical, 7,926 frames |
| same | misprediction test, `play` / `suppress` / `dedupe` sounds | (the old reference had the same fault) | identical, 7,932-7,934 frames, all three |
| Ice Climbers/Olimar PS2, single core | sync test | differs from frame 2,687 (`distance` 2) | identical, 21,766 frames, to game set |

So with gp-v10 even a plain sync test drifted from the real game within seconds, and its own first-run-against-resimulation check stayed silent. The other variants pin it to the list heads: restoring only `lbl_8049E594` (12 bytes) is enough to match the ground truth; restoring only the effect record is not.

**Evidence in sessions.**
- Replays of the three diverged `s7` sessions with gp-v11: host and join replays identical to the end (they had diverged at game frames 6,661, 17,877 and 5,690). The host replay of run 1 equals the no-rollback ground truth.
- Mario/Marth on Final Destination, **dual core**, `typical` (40 ms, ±8 ms, 0.5 % loss), gp-v11, sound bookkeeping on (`s8`, build `gprbw-p`; `s10`, build `gprbw-t`): **10 complete matches, all to game set with 0 confirmed-checksum mismatches and identical per-frame traces**: 24,870, 23,283, 19,473, 21,602, 27,664 (`s8`) and 21,082, 23,513, 14,661, 23,252, 26,875 frames (`s10`), 647-1,039 rollbacks per peer, deepest 7. Before the fix the same matchup diverged in 6 of 7 (Phase 4), and in 3 of 4 with gp-v10 (`s7`). Five more `s8` sessions ended early, not by a desync: four with `peer timed out` (237-13,457 frames, 0 mismatches up to there) while the machine ran 10+ Dolphin instances, one failed to start (harness time-out); three `s10` runs failed to start for the same reason (harness port collision or time-out under load).
- Fox/Falco on Battlefield, dual core, `typical`, gp-v11 (`s9`): 3,835 and 7,581 frames, both to game set, 0 mismatches, traces identical.
- Sync tests with gp-v11, single core, `distance` 2, all to game set with 0 mismatches: Ice Climbers/Olimar PS2 28,793; Ice Climbers/Charizard with items 11,408; Mario/Marth FD 10,356; Mario/Marth FD with items 19,205; Link/Snake 28,299; Toon Link/Diddy 26,034; Peach/Game & Watch PS2 22,581 and Smashville 10,165; Fox/Falco 3,981; Squirtle/Zelda 28,793; R.O.B./Olimar 28,793, 28,122, 22,248 and 28,793; Ice Climbers/Olimar 28,793 and 25,027; Ice Climbers/Charizard with items 16,615 and 18,926. Two of these runs had one 11-frame burst each (R.O.B./Olimar at game frame 8,445, Ice Climbers/Olimar at 25,178): the camera quake, fixed in gp-v12 (below).

**Not restored, on purpose:** the task-id counter `gUnk8059c66c` (0x8059C66C, `gfTask::updateId`). A resimulated frame gives new objects ids one higher than the other peer's (seen in the dumps: 0x8000000F against 0x8000000E). Ids are compared for equality only as far as seen, and restoring the counter would hand out ids still held by tasks that survive a rollback outside the set. No divergence traced to it.

### 11-frame desync bursts in sync tests: the camera quake (gp-v12)

Rare sync-test bursts of exactly 11 consecutive frames whose fighters' checksum differed between first run and resimulation, then agreed again: gp-v10 Ice Climbers/Olimar at frames 11,748 and 11,807, Ice Climbers/Charizard with items at 11,284; gp-v11 R.O.B./Olimar at game frame 8,445 and Ice Climbers/Olimar at 25,178 (about one per 100,000 frames).

**Reproduction.** Sync tests now write pass logs as well (`gprb_synctest.py --pass-log DIR` saves a countdown state and `<name>-<n>.synctest.m0`). The replay of the Ice Climbers/Olimar run reproduced the burst at the same frames with the same checksums. `PPR_GPRB_INTERP_FROM=25172` ran the replay with the JIT up to 6 frames before the burst and then under the interpreter, and `cpu_trace` recorded game frame 25,178's first run and its resimulation (`gprb_mispredict.py --trace-frame 25178`): 1.9 M instructions each. `gprb_resimtrace.diff` shows the first value difference that is not a tick: in `cmReqQuake__FiP5Vec3f` → `fn_8009D564`, a load of `+0x270` of the camera quake controller (0x805B69E0, pointer at .sbss 0x805A0280) returns 0 in the first run and 0x10 in the resimulation; control flow splits right after.

**Cause.** The quake controller is a System FW block (0x805B69C0, 0x2A0 bytes with its header) next to `gfCameraManager`, outside the set. A quake request sets the flag at +0x270 and the amplitude at +0x268. The first run of the frame set them; the load did not clear them; the resimulation took the "quake already running" path with another amplitude, and the fighters' checksum (instance, damage, stocks, posture x/y, status kind) differed for the quake's 11 frames, then agreed again. Which field moved was not isolated; the in-set difference at the first burst frame is in the fighters' model matrices (translations about 3.5 units apart).

**Fix (gp-v12, `b79fe057cf`, the default):** gp-v11 plus 0x805B69E0+0x280. The same replay with gp-v12: 0 differences (gp-v11: 11). Ground truth with gp-v12: Mario/Marth FD sync test and dedupe misprediction test identical for 7,919 and 7,932 frames, Ice Climbers/Olimar sync test identical for 21,766 frames. On the final build (`gprbw-w`, gp-v12 and sound bookkeeping by default): sync tests R.O.B./Olimar 28,439, Peach/Game & Watch PS2 17,030 and Mario/Marth FD with items 19,595 frames, 0 mismatches (three more runs failed to start under load); dual-core Mario/Marth FD sessions (`s11`) 24,152, 28,793, 26,048, 22,492 and 11,650 frames to game set, 0 mismatches, traces identical, and one ended by `peer timed out` at 3,491 frames (0 mismatches).

### Sound: stop and re-attach (Slippi-style bookkeeping)

`dedupe_resim_sounds` (`980673530a`) now does what Slippi's sound handling does:
- every sound a frame starts is recorded with the game's handle (`GprbSoundAttachHook`, a Start hook at `detail_SetupSound`'s attach path 0x801C9C70, plus the allocation hooks);
- a resimulated pass that starts a sound id an earlier run of the same frame started, while that sound still plays, does not start it again: `detail_SetupSound` continues at its attach path with the old sound, so **the game's handle is re-attached** to the playing sound. If another handle took the sound over in the meantime (`sndSystem::playSE` keeps its own 16-slot handle table, outside the set, and a resimulation picks a different slot), that handle gives it up first;
- sounds an earlier run started that the corrected run does not start are **stopped** at the top of the next loop: a guest call of the sound's `Stop(0)` (vtable +0x18), with the CPU registers saved and restored around it.

**How it is verified (every instance is muted).** `gprb_sound_state` walks the sound archive player's three instance managers (wave, sequence, stream: SAP+0x38/0x60/0x88) and lists every allocated sound: id, general handle (+0x8), whether a handle owns it, and sound ids allocated more than once. `gprb_mispredict.py --sound-sample` samples it twice a second during a dual-core misprediction test (Mario/Marth FD, `distance` 4, both ports mispredicted, the same recorded input in every mode), and the session status counts re-attaches, moves, stops and sounds already gone.

Dual core, `distance` 4, Mario/Marth FD, both ports mispredicted on every frame's first run (input of 3 frames earlier), 7,930 frames, about 270 samples each (raw `run/qa/gprbw/f-fmp*.json`):

| Mode | Sounds playing (avg / max) | Sound ids allocated twice at once (avg / max) | Orphans | Resimulated allocations | Gameplay vs ground truth |
|---|---|---|---|---|---|
| `play` (resimulations start sounds again) | 3.99 / 18 | **1.79 / 12** | 0 | 3,072 started again | identical |
| `suppress` (Brawlback: resimulations get no channel) | 4.42 / 11 | 2.41 / 7 (the mispredicted runs' sounds are never stopped) | 0 | 3,105 suppressed | identical |
| `dedupe` (stop + re-attach) | 1.55 / 6 | **0.03 / 1** | 0 | 2,926 matched an earlier run: 2,656 re-attached, 270 already finished (not restarted); 146 new; 15 stopped (29 already finished) | identical |

"Allocated twice at once" is a sound playing twice; it is what a player hears as a doubled sound. "Orphans" are sounds no handle owns: none in any mode (sounds the game starts through `sndSystem::playSE` are owned by its own handle table). The 2,656 re-attaches also show that the game's handles end up on the playing sounds, so the game can still stop or change them (a charge loop, a held move). This test is far harsher than a session: every frame is rolled back and resimulated with changed input.

`dedupe` is now the default of network sessions (`d31f69fc54`) and of the online backend; `suppress_resim_sounds` still selects Brawlback's behaviour, `dedupe_resim_sounds=false` the old one. The dual-core sessions `s8`/`s10` above ran with it.

**What this cannot show:** audible artefacts (a stop cuts a sound without a fade; a re-attached sound keeps the pitch or volume the discarded run gave it). Those need ears on an unmuted instance.

## Phase 7: the real online path (the default backend, from the online CSS)

**Merged** into `rollback-fixes` (`dolphin/`, merge `df44299556`, 2026-10-07; the worktree `dolphin-gprb` is unchanged). On `rollback-fixes`:
- `aedcf62a51`: the gameplay session is **the default online backend** (`[Online] SessionBackend = gameplay`; `netplay`, the synchronized reboot, stays selectable). DolphinQt's main window and DolphinNoGUI's `main` register it at start-up (`Gprb::RegisterOnlineBackend()` = `RegisterFactory("gameplay", Gprb::MakeOnlineBackend)`), before `SelectConfigured()`. The lobby and PPOM version 2 (SESSION, LOCAL), below.
- `da2cf9b595`: Brawl Online branding in DolphinQt.

- `b882222f2b`: the render window's title starts with Brawl Online.

Game side: `game-code` `pponline` `441eb31`, `3c0fdb6` (`docs/game-code.md` §11). Harness: `harness/tools/online_set.py` (the set, shared by the test and the launcher run).

### How a real session runs now

No reboot and no Dolphin window change: each player's game stays on its own online CSS.

1. **Matchmaking** (Direct, from the in-game keypad) hands the connected peer to `Gprb::Session` on the punched port (Phase 4, "Online hand-off"). The game's search already locked the player in for game 1; the lock-in reaches the session through LOCAL.
2. **The lobby** (`Gprb::Session`, Slippi's `MATCH_SELECTIONS`): both peers send their lock-in (gmCharacterKind, costume, stage pick, the game number it is for, ready) in their control messages. When every player is locked in for the next game, the **host decides the setup**: P1 = the host, P2 = the joiner; the stage is the losing player's pick (Direct), else any pick, else random from the match's `stages` list (the server's list for the mode, P+ v3.2's legal list in `server/config/rulesets.json`; `Gprb::Session::DefaultStages()` if the server sends none). Since branch `unranked` (2026-10-07, merged as `4944245954`) the random stage comes from Slippi's stage pool (no stage again until the list is used up). A pick is played as it is, even outside the list: Slippi does not restrict Direct's stage select. The joiner takes the host's setup. The winner of each game is read from the state both peers end on (more stocks, then less damage), so it is the same on both.
3. **SESSION** (written by GameBridge only outside matches, the same on both machines) gets the setup; each game leaves its CSS for the match, builds it with the Versus sequence's own setup from SESSION, and loads (`docs/game-code.md` §11).
4. **The match** starts exactly as in Phases 4-6: at the first pass through `scMelee` both seed the RNGs from the session seed and the match index and the joiner takes the host's init block; at the first simulation frame the barrier compares the setup hash and copies the host's frame counters, RNGs, serial counter and task order; the countdown runs without rollback; GekkoNet starts at frame 240 (120 since Phase 21) behind the start barrier; region mode gp-v12.
5. **Game set:** both end on the same frame, the game goes straight back to the online CSS (no results screen), the connection stays, `match_index` + 1. START locks in for the next game; Direct's loser picks the stage on P+'s stage select first.
6. **Disconnects** (design 5.6): a peer that leaves (hold Z) or goes silent (7.2 s) ends the session; so does a session that gives up on the way into a match (`Phase::Error`: a barrier's check or timeout, a failed start, here or on a peer that leaves with why). LOCAL `disconnected` is set (for a give-up since 2026-10-12: before, the game was not told and played the match on alone and unsynced, with the local pad on P1, and a ranked CSS waited for a game that never came; a give-up now ends a ranked set with both players reporting the opponent gone: TERMINATED, nobody rated); in a match the game plays the error sound, draws "DISCONNECTED" in red at the top of its HUD and, 90 frames later, ends the match as the pause screen's quit does (no "GAME!"), then goes back to the CSS; GameBridge's next `GET_MATCH_STATE` cleans up and reads IDLE. Dolphin's red OSD "DISCONNECTED" only stands in if the game did not show the text within 30 frames.

What the plugin must never do in a match, and does not: read the mailbox, or let anything that differs between the machines change game state. Its `.data`/`.bss` is in the region set; the mailbox and LOCAL are excluded (one range); SESSION is constant during a match.

### Results

All on this PC (shared with another agent's three Dolphin instances), both peers on localhost, dual core, D3D11, muted, P+'s rules shortened by the tests to 2 stocks / 2 minutes (written into the set rule on both CSSs; part of the setup both build).

Two-game Direct sets from the in-game menus (`online_set.play_set`). Rollbacks per peer are low: both peers are on localhost and the random macros predict well.

| Run | Game | Stage | Frames (both) | Rollbacks | Confirmed checksums | Traces |
|---|---|---|---|---|---|---|
| `test_direct_set_under_the_gameplay_session`, build `b882222f2b` (DolphinNoGUI) | 1 | 0x0C Frigate Husk (random) | 7,193 | 0, 3 | 7,178 compared, **0 mismatches** | identical |
| | 2 | 0x02 Final Destination (the loser's pick) | 1,361 | 0, 3 | 1,346, **0** | identical |
| the same test, build `da2cf9b595` | 1 | 0x01 Battlefield (random) | 1,427 | 1, 3 | 1,412, **0** | identical |
| | 2 | 0x02 Final Destination (the loser's pick) | 1,507 | 0, 1 | 1,492, **0** | identical |
| `e2e_launcher.py`, two launchers and two Qt `Dolphin.exe`, build `b882222f2b` (`run/artifacts/e2e-launcher/gpon-e2e-final-20261007-125651/`) | 1 | 0x05 Metal Cavern (random) | 1,593 | 0, 3 | 1,578, **0** | identical |
| | 2 | 0x02 Final Destination (Alice lost and picked) | 1,376 | 0, 5 | 1,361, **0** | identical |
| `e2e_launcher.py`, build `da2cf9b595` (`gpon-e2e-20261007-115717/`) | 1 | 0x2D Dream Land (random) | 4,086 | 11, 0 | 4,071, **0** | identical |
| | 2 | 0x02 Final Destination (Bob lost and picked) | 3,448 | 3, 0 | 3,433, **0** | identical |

Every game ended with game set on both peers on the same frame.

No reboot (checked by `harness/tools/online_set.py`): the emulated frame count, the plugin's own frame counter and the PPOM block address only moved forward / stayed put, no netplay session ran, and GameBridge never lost the block. Both games built the same `gmGlobalModeMelee` setup (compared field by field) with the same setup hash, and both were back on the online CSS after each game, still connected, with the lobby at the next game and the same winner.

Development runs of the same flow (a scratch driver, 1-3 games each): 10 more games, 847-2,584 frames, all to game set with 0 confirmed-checksum mismatches.

`test_opponent_leaves_in_the_middle_of_a_game`: the guest's Dolphin is closed in a match; the host sees the drop after 7.3-7.4 s, the game ends and the host is back on its CSS, idle. The same with the host's Dolphin closed (the guest survives): dropped after 7.4 s, back on the CSS.

The launcher path (`harness/tools/e2e_launcher.py`) logs in through both launchers, presses Play, and drives both Qt `Dolphin.exe` from the main menu through the set above: both Dolphins' windows are "Brawl Online" (main window) and "Brawl Online | Project+ Dolphin b882222f2b | JIT64 DC | Direct3D 11 | HLE | ..." (render window), no NetPlay window, muted.

**Regression runs on the final build** (`b882222f2b`, frozen as `run/bin/gpon-final`):
- `harness/tests/test_online_game.py`: 8 passed (the menus, recent codes, CSS lock, Unranked's server error, the set above, the in-match leave, the netplay fallback hand-off);
- `harness/tests/test_online.py`: 7 passed (the netplay hand-off test now selects `backend="netplay"`);
- `harness/tests/test_rollback.py`: 14 passed (whole-machine netplay rollback, sc and dc);
- sync tests (`gprb_synctest.py`, gp-v12, single core, `distance` 2): Fox/Falco Battlefield 3,689 frames, Peach/Game & Watch PS2 26,175 frames, both to game set, 0 desyncs;
- network sessions through netsim (`gprb_session.py`, `typical`): single core 4,506 confirmed frames, dual core 4,780, 7,451 and 2,058, all 0 mismatches with identical traces. Two more dual-core runs failed to start (the harness's first `pad_set` timed out at start-up while the machine also ran another agent's three instances; Phase 6 open issue 3 saw the same), and the pre-merge build started its one try.

### Open issues of Phase 7

1. **Real network conditions** were not exercised through the in-game flow: the matchmaking P2P link is direct on localhost (the netsim tests of Phases 4 and 6 drive `gprb_connect` directly). The session code is the same; a netsim between two in-game peers is still to do.
2. ~~The game-side gaps~~ (`docs/game-code.md` §11): done 2026-10-07, see "Slippi parity round" below.
3. Ranked and code-based Teams are not exercised (Unranked is since 2026-10-07: `harness/tests/test_online_unranked.py`, a two-game set from the in-game Unranked search); SESSION and the lobby are sized for 4 players, the session itself runs 2.

### Slippi parity round (2026-10-07)

Game side `game-code` `pponline` `7ca3a7e` (PPOM v3), Dolphin `rollback-fixes` `c27636d256`; details in `docs/game-code.md` §6 and §11.
- **Each player's own controls.** The name tag a player picks on the online CSS travels with the lock-in as the design's port values (the tag's name, rumble byte and P+'s 0x2D-byte controls layout): LOCAL `own` → `Gprb::Session::LockIn::port_values` → the control messages (`"pv"`) → the host's `MatchSetup` → SESSION `players[i].pv` on both machines. At the match start the game's hook on ipPadConfig's setter (`0x80110550`) gives each port its player's layout from SESSION, the same on both machines. `SetupKey` (compared at the barrier) now includes `g_PadConfig`'s GameCube layouts and player → pad map. Dolphin's own controller mapping is applied before the game reads the pad, so it reaches the peer as that player's input.
- **The CSS remembers** the character, costume and tag after a match and after the stage select.
- **Disconnect in a match:** DISCONNECTED in the game's HUD with the game's font, the LRAS-type end without "GAME!" (`stOperatorInfoMelee` flags `0x70`), Dolphin's OSD only as a fallback (`game_bridge_status.osd_disconnects`).
- **Direct's loser's stage select is not restricted** (Slippi parity); P+'s stage striking is kept behind a debug flag for Ranked.
- **Menus:** WITH FRIENDS → Direct / Teams, WITH ANYONE → Unranked / Ranked (Brawl's Wi-Fi OPTIONS page, labels in the game's font).

Results (`harness/tests/test_online_game.py`, DolphinNoGUI built from this change, both peers on localhost, dual core, D3D11, muted):

| Test | Result |
|---|---|
| `test_direct_set_under_the_gameplay_session` | game 1 Yoshi's Island (0x0D, random): 1,604 frames, rollbacks 0/3, 1,589 confirmed checksums, **0 mismatches**; game 2 Final Destination (the loser's pick): 1,440 frames, rollbacks 0/6, 1,425, **0**; both CSSs showed the character again after game 1 and after the stage select |
| `test_each_player_keeps_their_tag_controls` | A ("NoTap") held up by A's Dolphin mapping stayed on the ground, B (defaults) jumped, on both machines; **0 mismatches** over the confirmed frames |
| `test_opponent_leaves_in_the_middle_of_a_game` | dropped after 7.31 s; HUD text at once; quit flags 90 frames later; `scMelee` left 110 frames after the text; back on the CSS idle, character selected; no OSD message |
| the whole of `test_online_game.py` (9 tests, `rollback-fixes` `c27636d256`, plugin `7ca3a7e`) | **9 passed**; its set: game 1 741 frames (rollbacks 0/11, 726 confirmed, 0 mismatches), game 2 1,983 frames (0/1, 1,968, 0) |
| `test_online.py`, `test_rollback.py` (same build) | **7 passed**, **14 passed** |
| `e2e_launcher.py`, two launchers (rebuilt bundle) and two Qt `Dolphin.exe` (`run/artifacts/e2e-launcher/slp-e2e-20261007-144841/`) | game 1 Metal Cavern (0x05, random): 2,641 frames, rollbacks 0/2, 2,626 confirmed, **0 mismatches**; game 2 Final Destination (Bob lost and picked): 4,076 frames, 0/7, 4,061, **0**; Bob's CSS showed his character again after the stage select; both launchers' rules checkbox read "I accept the Brawl Online Rules" |

**The launcher label.** The earlier e2e runs still saw "PlusOnline Online Rules" because they drove a stale bundle: `launcher/release/app/dist` was built at 06:49-06:58, before the rename commit `6d0c6913` (09:37), and nothing checked it (`launcher_app_dir()` existed but was never called). Rebuilt with `npm run build`; `e2e_launcher.py` now refuses a bundle older than `launcher/`'s last commit or any file under `src/`/`locales/` (`--allow-stale-launcher` overrides) and records and checks the rules label (`summary.json` `rules_labels`).

### The `unranked` merge (2026-10-07)

Dolphin `rollback-fixes` `4944245954` merges branch `unranked` (`6449517bc1`): the server's `stages` list with Slippi's stage pool for every random stage (every Unranked game, Direct's game 1). Kept from `rollback-fixes`: GameBridge and the PPOM v3 SESSION/LOCAL layout (the branch never touched it). Dropped from `unranked`: replacing a Direct loser's pick outside the list with a random stage (Slippi does not restrict Direct). Plugin `pponline` `7ca3a7e`; DolphinNoGUI built from the merge, muted, D3D11, both peers on localhost.

| Test | Result |
|---|---|
| `test_online_unranked.py` (3 tests, two-stage server lists) | **3 passed**. Unranked: game 1 Smashville (2,363 frames, 0 mismatches), game 2 Dream Land (4,282, 0). Direct: game 1 Dream Land from the list (2,883, 0), game 2 Final Destination, the loser's pick from outside the list (2,399, 0) |
| `test_online_game.py` (9 tests) | 8 passed in the full run; `test_each_player_keeps_their_tag_controls` read A's stick at 0 on both machines once (A's Dolphin mapping did not reach the game) and passed when run again |
| `test_online.py`, `test_rollback.py` | **7 passed**; **14 passed** over two runs (the cases that failed did so connecting to their own harness port, see open issue 8) |
| `e2e_launcher.py` (`run/artifacts/e2e-launcher/mrg-e2e-20261007-162710/`) | game 1 Green Hill Zone (0x23, random): 755 frames, 0 mismatches; game 2 Final Destination (Bob lost and picked): 4,595 frames, 0 mismatches |
| `cargo test --workspace` (server) | all passed |

## Phase 8: the coverage sweep's failures (gp-v13 to gp-v19)

Worktree `dolphin-gprb`, branch `gameplay-rollback`, after merging `rollback-fixes` (`c27636d256` fast-forward, then `4944245954`, the `unranked` merge). The failures are the coverage sweep's (`docs/gprb-coverage.md`, gp-v12). Frozen build: `run/bin/gprb-e642b3ce98`. **Default region set: gp-v19** (C++ defaults and every tool).

### Method

Every failure the sweep kept a replay for (18 runs: the countdown savestate and the pass log in `run/qa/sweep2/work/<id>/`) was replayed exactly, with rollbacks as recorded, and compared with its ground truth (the same pass log flattened, `gprb_passlog.py flat`, no rollback). First, on the merged build with gp-v12, four of them were run again and reproduced the sweep's result to the frame (`f-wario-bowser` RNG at game frame 1706, `i-mario-marth` 4097, `v-zelda` 929, `m-yoshi` hung at session frame 97). A region set under test is passed to the replay as a JSON path, so no rebuild is needed for a region-set change.

Tools used (scratch scripts, the same harness commands as before):
- the replay against its ground truth with a stall detector (20 s without progress = hang, then the main thread's saved context and a back chain);
- `PPR_GPRB_PROBE` (now also r5/r6, and in every session phase) and `PPR_GPRB_RNG_LOG` (now also during the load and the countdown) on both runs;
- `cpu_trace` of one game frame in the flattened and in the rolled-back replay (`PPR_GPRB_INTERP_FROM`), diffed with resynchronisation after interrupts (interrupts arrive at different instructions in the two runs; the old diff stopped at the first one), loads and stores separately;
- region-set dumps (`PPR_GPRB_DUMP_FRAMES`) of both runs at a few frames, diffed per heap, and full dumps of one run at several frames, scanned for words outside the set that change and point into it;
- a list of every function-local static in the DOL (guard byte plus `__register_global_object`) and of every DOL object the set covers only in part.

Every dump was deleted after use.

### Family B: the early hang in mirror matches (gp-v13)

**Cause.** `fn_80174434` returns one of nw4r::ef's seven draw strategies: function-local statics in DOL .bss (`lbl_804A3E90`, 0x578 bytes), each built on first use behind a guard byte in .sbss (0x805A04F0-0x805A04F6). The guards are outside the set; `dolw-g1` restored four granules of the objects, among them strategy 1's vtable (0x804A3F64). When the first particle drawn with strategy 1 appeared in a frame that was then rolled back, the load put the pre-construction zeros back while the guard stayed set; the object was never built again. The next draw (`fn_801638D0` walks an emitter's particle managers, `fn_8016DE08` calls `strategy->vtable[3]`) called through a zero vtable: the main thread ran lowmem from 0 to 0x20 (`lr 0x80163918`). Mirrors hit it early because both fighters' effects use the same draw types. The replay with probes showed the zeroed object in the hung state; the partly covered statics list shows it is the only DOL static whose object and guard straddle the set.

**Fix.** gp-v13 removes 0x804A3E90+0x578 from the set (rendering state only); gp-v19 also excludes it byte-precisely, because a range added later shares a granule with it.

### Family D: items and Smash Balls (gp-v14 to gp-v16, the file IO wait)

Four separate causes, found in this order with the replays of `f-wario-bowser` and `i-mario-marth`:

1. **The camera subject list (gp-v14).** `cmSubjectList` (DOL .bss `lbl_8049DEDC`, `{count, first, last}`; `getSubjectByPlayerNo__13cmSubjectListFUl`) links the camera subjects of fighters and items, which live in the instance heaps. An item created or removed in a rolled-back frame left the head pointing at the discarded run's node: the re-created node was linked to itself. Flat and rolled-back runs then had different cameras from frame ~1000 (dumps: `gfCameraManager` and every view matrix), the Smash Ball, whose flight is bounded by the camera range (`stPositions` code among its RNG callers), moved differently, and at game frame 1706 the rolled-back run drew 5 extra randoms for a spawn the flat run did not make (RNG logs of both runs). The dumps also showed the self-linked node: `0x814CA340 → {0x814CA340, 0x814CA340}` against `{0x8049DEE0, 0x812C72C0}`. This list is also what Family A's mirror hang looped on (`fn_8009EFCC ← fn_8009EC5C`).
2. **Mid-match file loads (the file IO wait, gp-v15).** Items preload Pokémon and Assist Trophy resources during the match, and Final Smashes and transformations read fighter files (below). `gfFileIOManager` (`*0x8059FFF4`) queues requests; the main loop's IO update (`fn_80022F84`, called once per pass) hands them to the IO thread, which reads while the main thread waits for the retrace. So the frame on which a load completed depended on emulated time, which region mode does not rewind, and a rollback could restore the destination buffer under a read in flight. Now, at every loop top of a session (and before the base snapshot), while the IO manager has a queued request, the main thread runs the manager's update and waits one more retrace, as guest calls that return to the loop top (`RunIoWait`, GameplaySession.cpp). A load requested in frame N is complete before frame N+1 on every peer and in every pass, and nothing is in flight at a save or a load. gp-v15 adds the IO manager's queues and request pool (System FW 0x805BF860+0x5760, the manager 0x805CA1C0+0xA0): requests are allocated by the game and held for a few frames, and the pool must roll back with the handles. `gprb_status` counts `io_waits`, `io_wait_retraces`, `io_wait_timeouts` (600 retraces). Since gp-v25 (2026-10-27, All-Star's fighter change: `docs/design/special-rules.md` §4) the wait also lasts while Brawl's sound loader has a sound group load or free queued or running (`sound_waits` counts those waits), and the sound heaps are in the set. Since 2026-10-29 the wait runs unthrottled (`CoreTimingManager::SetRollbackLoadWait`; `PPR_GPRB_LOAD_WAIT=throttled` keeps the console's speed, for comparisons), and, with the audio clock waiting for re-runs (the default), the audio DMA holds during it: no frame runs and nothing new is shown during the wait, and the loads end between the same two frames at any host speed, so only its wall-clock length changes (the lag between stocks when the character changes). All-Star's fighter change waited 18-30 retraces, 0.3-0.7 s at the console's speed (3.6-4.5 s a match in the harness's self-destruct sessions); unthrottled 5-25 ms a wait, 50-180 ms a match. A file the host reads slowly still takes its time: the first load of a fighter from a cold disk cache of the SD image took up to 1.5 s on the test machine (two Dolphins on one nearly full drive; Dolphin's stall tracer had the CPU thread in `ReadFile`). `gprb_status` adds `io_wait_ms` / `io_wait_ms_max`; a wait of 10 retraces or more, or 50 ms or more, is logged ("gprb: waited N retraces (M ms) at frame F for file IO and sounds"), and the session's end logs the totals ("gprb: load waits: ..."). Since 2026-11-02 (bug report #215, the sudden death after a double KO: `docs/game-code.md`, the flow's step 4) it also waits while a music stream is set up and active but not prepared (`StreamPreparePending`): Brawl rebuilds a sudden death's stage once its music is prepared, which took one frame more on one machine.
3. **The archive manager (gp-v16).** `gfArchiveManager` (System FW 0x805BB860, `*0x8059FFA0`) lists every loaded `gfArchive`; the archives live in the heaps they were loaded into. An archive loaded or released in a rolled-back frame (Pokémon and Assist Trophy preloads, transformation and Final Smash files) left the head stale and the re-created archive linked to itself (dumps: node 0x91A6A420 `{0x91A6A340, 0x91A6A340}` against `{0x91A6A340, 0x80BD4A00}`). `gfArchive::update`'s "File Clone" looks archives up in this list.
4. With 1-3, `f-wario-bowser` and `i-mario-marth` replay identically to their ground truth through game set (4,348 and 5,173 frames).

The three item hangs (`i-fox-falco` in nw4r g3d, the two `GXWaitDrawDone` waits of `f-ice_climbers-peach` and `f-olimar-lucario`) replay to the end of their logs without a hang and without a difference from the ground truth from gp-v17 on.

### Family A: Zelda/Sheik transformations (gp-v15 to gp-v17)

A transformation is a fighter change (`#fighter change begin` / `end`): both instances exist from the start, but the fighter's resource heap gets the other form's motion and model files (`FitSheikMotionEtc.pac` 3.1 MB and `FitSheik00.pac`, read from the SD card; or `File Clone` from a loaded archive). In the rolled-back replay every resimulation of the frame that started it issued the reads again and they completed at game frame 923 or 924 depending on the pass; `change end` was never logged, and at game frame 929 the active instance read garbage (x = 0x80789790). With the IO wait the reads complete at 923 in every pass; with the archive list (gp-v16) `change end` appears and the change completes; then a later render hang remained (game frame 1224, main thread at 0x20 with `lr 0x8019D990`, in `gfTaskScheduler::render → fn_8000E214 → fn_8000F4F0 → fn_8000EB1C`): the scene keeps per-model records in DOL .bss (`lbl_80494E00`, `lbl_80494EE8`, 0x80494E00+0x3C0) with pointers into the fighter's resource heap (0x915712A0 ↔ 0x915FB960 at each transformation) and instance heap, and `dolw-g1` restored only two of their granules. gp-v17 restores them whole. `v-zelda`, `v-sheik`, `m-zelda`, `m-sheik`, `f-zelda-sheik` then replay without a difference.

### Family C: Meta Knight (gp-v17)

Both Meta Knight hangs had the same signature as Family A's last one (`lr 0x8019D990`, `fn_8019D950` calling a g3d object's `vtable[3]` through a garbage pointer, from the render). With gp-v17 `v-meta_knight` and `m-meta_knight` replay to the end of their logs (921 and 725 session frames, where they had hung) without a hang or a difference.

### Family E: late drifts in mirrors (gp-v18)

`m-mewtwo` and `m-wolf` replay identically from gp-v17 on (Wolf's `changeStatus` messages pointed at articles; one of gp-v13 to gp-v17 covers them; not bisected further). `m-donkey_kong` still drifted at game frame 5644: P1's x stayed at -16.24 for five frames where play without rollback moved it. The traces of that frame were identical in the flat and the rolled-back run (loads and stores), so the state differed before the frame; the first run of the frame against its resimulation differed in two bytes at 0x805B75DA/DB (0x01 against 0x41), written by the stick conversion (`fn_8004897C`) and P+'s hook in it (0x80579398). They belong to the controller configuration object (System FW 0x805B7480+0x1E0, `*0x805A00C8`): the per-port button layouts, then per-port stick state the main thread updates every frame. gp-v18 adds it (and excludes the first 32 bytes of the next block, the bottom of a thread stack that shares the last granule). `m-donkey_kong` then replays identically through game set.

### Final Smashes (gp-v19, `PPR_GPRB_FORCE_FINAL`)

The sweep never saw a Final Smash. To force one, `PPR_GPRB_FORCE_FINAL=<port mask>` (diagnostics) makes the session call `ftManager::setFinal(entry id, false)` (sora_melee .text+0x10D878), as a broken Smash Ball does, for those ports at the last countdown frame, before the base snapshot; the ground-truth replay does the same. (Setting only the owner's final flag, `ftOwner::setFinal`'s bit, did not start one.) The random fighters then use it at their first neutral B.

With gp-v18, Wario/Bowser hung at game frame 815, when Wario-Man turned back into Wario: the main thread looped in `fn_8016EBB4` (`fn_8016EDA8 ← fn_8001ACC4`), nw4r::ef. The EffectSystem (DOL .bss `lbl_8049EDD8`, 0x5068 bytes: the effect, emitter and particle managers' activity lists and pools, whose objects live in the Effect heap) was covered by `dolw-g1` only in a few granules; Brawlback restores it whole. gp-v19 adds it and ef's resource list (`lbl_804A3E70`).

Forced Final Smashes on gp-v19, each a replay of a sweep pass log with both ports given their Final Smash, against its own ground truth:

| Pair (kept pass log) | Final Smash types | Evidence it ran | Ground truth without vs with the FS | Rolled back vs ground truth |
|---|---|---|---|---|
| Wario vs Bowser, FD | transformations (Wario-Man, Giga Bowser) | `#fighter change begin` at game frame 402, back at 812; game set at 2,881 instead of 4,348 | differ from game frame 332 | **identical**, 2,881 frames to game set (gp-v18: hang at 815) |
| Olimar vs Lucario, BF | cutscene (End of Day), beam (Aura Storm) | P1 status 274 (neutral B) becomes 278/279 at game frame 525 | differ from 525 | **identical**, 3,161 frames to game set |
| Mario vs Marth, FD | projectile (Mario Finale), cutscene (Critical Hit) | match ends at 4,182 instead of 5,173 | differ from 492 | **identical**, 4,182 frames to game set |
| Samus vs ZSS, BF | beam (Zero Laser), transformation (Power Suit) | match ends at 3,639 instead of 7,161 | differ from 404 | **identical**, 3,639 frames to game set |
| Zelda vs Sheik, BF | arrows (Light Arrow) | | differ from 405 | **identical** to the end of the log (2,154) |
| Ice Climbers vs Peach, FD | Iceberg, Peach Blossom | | differ from 627 | **identical** to the end of the log (1,971) |

The sweep has a new group for this, `ffs` (7 pairs, below).

### Results on the kept replays

All 18 kept replays, rolled back as recorded, against their ground truth (raw: the scratch results of this phase, summarised here):

| Run | gp-v12 (sweep) | gp-v19 |
|---|---|---|
| `m-yoshi`, `m-ice_climbers` (Family B) | hang at session frame 97 / 26 | to the end of the log, identical |
| `f-wario-bowser`, `f-samus-zero_suit_samus` (D) | drift at 1706 / 1662 | identical through game set |
| `i-mario-marth` (D) | drift at 4097 | identical through game set |
| `i-fox-falco`, `f-ice_climbers-peach`, `f-olimar-lucario` (D) | hang | to the end of the log, identical |
| `v-zelda`, `v-sheik` (A) | drift at 929 / 788 | identical (`v-sheik` through game set) |
| `m-zelda`, `m-sheik`, `f-zelda-sheik` (A) | hang | to the end of the log, identical |
| `v-meta_knight`, `m-meta_knight` (C) | hang | to the end of the log, identical |
| `m-donkey_kong`, `m-mewtwo`, `m-wolf` (E) | drift at 5644 / 5529 / 4088 | identical through game set |

(`m-sheik`'s log ends where it hung, at game frame 2115; the two runs differ only after it, when the replay has no more input.)

### The clock and the match start (open issue 7)

What reads the console clock around a match (every `bl` to `OSGetTime` 0x801E1B34 and `OSTicksToCalendarTime` 0x801E1D80 in the DOL, the loaded RELs and P+'s code area, with Smashville loaded):
- the calendar (`OSTicksToCalendarTime`): Smashville's clock face (`st_village` `fn_70_CFAC`: hour and minute → the two hands' angles, two floats in a stage object, drawn only), the stage select's date strings (`sora_menu_sel_stage`), and two P+ codes that name files by the date (0x80568A10, 0x8056A22C); the stage select also writes the clock-derived Smashville variant into the `gmGlobalModeMelee` init block, which the joiner already replaces with the host's;
- the time base alone (`OSGetTime`): OS, GX, sound, network and profiling code, and the P+ counters in `sora_melee` `fn_27_1E8FEC` (the known tick-derived values of Phase 3). None of these was found to feed `g_mtRand` or fighter state.

So no clock-derived value was found that reaches the RNG before the barrier on its own. The failure's trace has a better lead: at game frame 242 P1 stands at x = -49.41 on the host and +50.59 on the joiner, i.e. at the other start point. The stage's constructor (`__ct__7stMelee`, sora_melee .text+0x238BDC) shuffles the fighters' start points (`stMelee +0x1B4`, 32 swaps of `randi`, which uses `g_mtRand`) and reads the init block (game mode, players), all during the load, before the barrier copies the host's RNG. The joiner's init block and both peers' seeds are applied at the first loop top in `scMelee`; a path into the match that builds the stage within the pass that switches the scene (the online CSS's Versus setup, unlike the stage select's path used by `gprb_session.py`) would shuffle with an unseeded RNG and a stale init block. With RTCs on both sides of 15:00 (`gprb_session.py --rtc-a 14:57:00 --rtc-b 15:00:00`, new option), Smashville sessions through the stage select passed (two matches, 0 mismatches), and the RNG logs of both peers between the seeding and the barrier were identical (105 calls; the shuffle right after the seeding).

Changes (`0422682986`), all in the session:
- **The match start** (the host's init block for the joiner, the three seeds, the serial counter) now runs at the first of: a loop top with the change to `scMelee` pending, the first loop top in `scMelee`, or **stMelee's constructor** (HLE hook at 0x809435F0). In the stage-select path it still runs at the loop top, before the constructor (log: `gprb: stage constructed (match N, seeded true)`); where the constructor came first the log says `RNG seeded ... at the stage's construction`.
- **The barrier's sync block carries the start point table** (`*0x80B8A428 + 0x1B4`, 4 words); the joiner takes the host's and logs `joiner took the host's fighter start points (...)` if it differed. The fighters are created after the barrier (game frames 2 and 92) and enter at these points.
- Diagnostics: `PPR_GPRB_PROBE` logs r5 and r6 too, and probes and `PPR_GPRB_RNG_LOG` also cover the load and the countdown.

Not done: the original failure was not reproduced (it needs the online CSS path between two logged-in instances), so whether the constructor ran before the seeding there is not confirmed; the new log lines will say so the next time.

### Family F: dual-core sessions

No session-specific cause was looked for: the failing pairs were run again on the fixed build first (`gprb_sweep.py` session runs, `typical`, delay 2, raw `run/qa/gfx-sess1`): Fox/Falco, Lucario/Mewtwo, Samus/ZSS, Sonic/Knuckles and Zelda/Sheik in dual core, and Zelda/Sheik in single core, all to game set with 0 confirmed-checksum mismatches and identical traces (161-333 rollbacks per peer in dual core). Then all 30 sessions of the full sweep passed (below). Their failures on gp-v12 fit the families above: dual core makes 2-4 times as many rollbacks, so a rare restore fault (a stale list head when an object is created or freed in a rolled-back frame, a load in flight) hits more often; Zelda/Sheik's were Family A.

### The full sweep on gp-v19

`run/bin/gprb-e642b3ce98`, gp-v19, the same 136 runs as the gp-v12 sweep plus the 7 forced Final Smash runs (`ffs`); `gprb_sweep.py run --out run/qa/sweep3 --jobs 3 --retry-errors`; details and matrices in `docs/gprb-coverage.md`.

| Group | gp-v12 | gp-v19 |
|---|---|---|
| vs Fox | 38 / 41 | **41 / 41** |
| mirrors | 29 / 42 | **42 / 42** (2 after reruns, see open issue 9) |
| stages | 10 / 10 | **10 / 10** |
| all items | 1 / 6 | **6 / 6** |
| Smash Ball only | 0 / 7 | **7 / 7** |
| forced Final Smashes (new) | - | **7 / 7** |
| sessions, single core | 13 / 15 | **15 / 15** |
| sessions, dual core | 10 / 15 | **15 / 15** |
| **all** | **101 / 136** | **143 / 143** |

Every sync test also matched its no-rollback ground truth to game set. In the `ffs` runs the forms seen include Wario-Man and Giga Bowser, and the logs show the fighter changes (Zelda/Sheik, Wario/Bowser).

## Phase 9: the base snapshot race (open issue 9)

Dolphin `rollback-fixes`, `001dd0b2df` (on `7788a27738`). Frozen build: `run/bin/gprb-001dd0b2df`.

### Cause

Not guest state: a race in the snapshot code (`RollbackManager`, Brawlback's, used by every mode).
- A save keeps only the 64-byte granules written since the previous save (the JIT's dirty bitmap) in a ring of 8 slots. A **base snapshot** holds all of RAM as of the frame before the oldest slot.
- When the ring is full, `SaveFrame` takes the oldest slot's granules out and merges them into the base snapshot **on a job thread** (`m_eviction_job`), then returns.
- `LoadFrame` restores each granule written since the target frame from the newest slot at or before the target that holds it, and **from the base snapshot** when no slot in the ring does. It never waited for the eviction job. The next save waited for it; the load did not.
- In a session or sync test the load comes right after a save (the last pass of an update saves, the next update loads). With the sync test's distance 7 the target is the oldest slot, so most granules come from the base snapshot.

If the job had not finished, the load read the base snapshot while it was being written. A granule last written in the evicted slot's frame came back one frame older, or torn. On an idle machine the job finishes first almost every time. A job thread that is slow to wake or is preempted loses the race. Since `204a906682` (2026-10-06) idle job threads sleep instead of spinning, so a kick has to wake them. The test instances also run at below-normal priority. Under load, both make the lag longer.

This matches every observation of issue 9:
- flat replays never failed (no loads);
- clean replays were byte-identical (no lost race, same memory);
- region dumps of a crashing replay matched a passing one until it lost the race;
- the crashes clustered when the machine was loaded;
- they hit nw4r ef/g3d first: effect and particle objects are written every frame, so one frame of staleness there means stale list links and vtable pointers.

### Reproduction

New tool: `gprb_replay_stress.py`. It replays one pass log N times (J at a time), optionally with N CPU-burning processes at normal priority (`--burn`). Each replay is compared with the ground truth (the flattened log); a stall in the running phase counts as a hang and keeps `cpu_state` and the main thread's back chain. The log: a fresh `m-yoshi` sync test on the frozen gp-v19 build (`gprb_sweep.py --keep-work`, new option; it passed); 7,194 frames. Then the same log cut at session frame 2,400 (every failure below happened before session frame 2,210), so that 50 replays on a loaded machine fit in about an hour.

| Build | Log | Load | Replays | Result |
|---|---|---|---|---|
| fixed, old load (`PPR_GPRB_EVICT_NO_WAIT=1`) | full | idle | 4 | 4 identical; 0-1 loads per replay found the eviction unfinished |
| fixed, old load, eviction delayed 3 ms (`PPR_GPRB_EVICT_DELAY_US=3000`) | full | idle | 4 | **4 hangs, all at session frame 51** (`srr0 0x20`, `lr 0x8072AB3C`) |
| fixed, eviction delayed 3 ms | full | idle | 4 | 4 identical to game set (7,185 loads per replay waited for the job) |
| old (`run/bin/gprb-e642b3ce98`) | full | `--burn 12` | 25 | **25 hangs** at session frames 51-1,143 |
| old | 2,400 | `--burn 12` | 12 | **11 hangs** at 51-2,202, 1 harness timeout |
| fixed | full | `--burn 12` | 1 | identical to game set (640 loads waited) |
| fixed | 2,400 | `--burn 12` | 54 | **53 identical, 0 hangs, 0 drifts**, 1 harness timeout while loading the savestate (open issue 8); in each replay 13-191 of its 2,393 loads (51 on average) found the job unfinished and waited |

So host load turns the failure from intermittent into certain, and the wait makes it disappear. The old build's hangs under load have the same signatures as the original reports: `fn_8005C2B0 ← fn_80017618` (the effect manager's list walk, as in the sweep's `m-yoshi`/`m-ness` hangs), `fn_8005B6F0`, `fn_80163FAC`, `fn_8019A874` jumping to `0x4E6F6464`, `fn_8016C870`, `GXSetFog`, and jumps to lowmem `0x20`. The other leads did not need testing: the failing replays used the Null video backend (no EFB copies to RAM) and single core (no GPU thread), and the forced delay alone produced the crash on an idle machine.

### Fix (`001dd0b2df`)

- `LoadFrame` waits for the eviction job before it reads anything (`WaitForEviction`). This costs nothing when the job is done; under `--burn 12` the longest wait was 57 ms.
- The job system: a job's completion count is decremented with release order and read with acquire (it was relaxed, which is correct on x86 only by accident of the hardware, and matters on ARM64 Macs). `Job::finish` no longer writes `is_done` into a job after the count drops, when its waiter may already have released the job's block.
- Diagnostics: `PPR_GPRB_EVICT_DELAY_US=N` (every eviction first sleeps N µs) and `PPR_GPRB_EVICT_NO_WAIT=1` (the old load). `gprb_status` reports `load_evict_waits` (loads that found the job unfinished) and `load_evict_wait_us_max`.

The race is in Brawlback's own snapshot code, so whole-machine rollback (netplay) had it too. Nothing in it is specific to Windows or D3D11: the replays used the Null backend in single core, and the code is the same on every platform, so the Linux and macOS builds had it too.

### Regression check: mirrors and forced Final Smashes

The fixed build (`run/bin/gprb-001dd0b2df`, gp-v19) ran the sweep's `mirror` and `ffs` groups: `gprb_sweep.py run --out run/qa/sweep4-i9 --groups mirror,ffs --jobs 3 --build run/bin/gprb-001dd0b2df`. The machine was otherwise idle apart from two instances of another agent.

| Group | gp-v19 (`sweep3`) | `001dd0b2df` (`sweep4-i9`) |
|---|---|---|
| mirrors | 42 / 42 (`m-yoshi`, `m-ness` after reruns) | **42 / 42** |
| forced Final Smashes | 7 / 7 | **7 / 7** |

Every run reached game set (7,193 session frames) with no sync-test mismatch. Every mirror matched its ground truth to game set. One run (`m-diddy_kong`) first failed while booting to the CSS: the harness connection was reset (open issue 8). It passed on `--retry-errors`. The forms seen include Wario-Man, Giga Bowser and the Zelda/Sheik changes. The ground-truth comparison of `ff-wario-bowser` and `ff-olimar-lucario` covers only the first 62 frames and none, respectively, as it did on gp-v19 (196 and 96 frames). That is an existing limit of the trace for these two forced runs, not a change.

## Phase 10: installs ran without the deterministic GPU thread

Dolphin `rollback-fixes`, `bd9ba09eb6`. Build used: `run/bin/gpudet-fix` (`bd9ba09eb6` plus the uncommitted `WiiRoot.cpp` NetplaySave change that 0.1.28 shipped).

**Symptom.** Client 0.1.28, Unranked over the internet, dual core, D3D11: two games in a row froze within seconds of the start (2026-10-08). The host's log: `session running (host; dual core true, deterministic GPU thread false)`, then `GFX FIFO: Unknown Opcode (0xcc)`; the CPU thread kept running JIT code while the video thread waited for work. The peer's side ended with the peer gone.

**Cause.** The dual-core design (this document's definitions, `docs/rollback-fixes-status.md` round 3) needs `GPUDeterminismMode = fake-completion`. It came only from P+'s `GameSettings/ID-Project+ Netplay Launcher.ini`, which the harness template has and installs do not: the launcher takes only the SD card, the launcher DOLs and `Sys/NetplaySave` from P+'s release (`launcher/src-tauri/crates/dolphin_install/src/pplus_release.rs`), and the Dolphin bundle ships `Sys/` only. The netplay layer's override (`NetPlayConfigLoader`) does not apply to gameplay sessions, which start in-game long after boot chose the mode. So every install ran "auto", i.e. off.

**Fix (`bd9ba09eb6`).** The fork's default is `fake-completion`. A session that still runs dual core without the deterministic GPU thread (an explicit `none`/`auto`) logs an error. `gprb_session.py` takes `--gpu <mode>|unset` (`unset` removes the key from the template's INIs, as on an install) and `--video`.

| Build | `--gpu` | Preset | Result |
|---|---|---|---|
| `gprb-001dd0b2df` | `auto` | typical | host hung at frame 89 (7 rollbacks), joiner `peer timed out` |
| `gprb-001dd0b2df` | `unset` | typical | host hung at frame 59 (7 rollbacks), joiner `peer timed out` |
| `gprb-001dd0b2df` | template (`fake-completion`) | typical | game set, 6,784 frames, 396/250 rollbacks, 0 mismatches |
| `gpudet-fix` | `unset` | typical | game set, 4,176 frames, 174/218 rollbacks, 0 mismatches |
| `gpudet-fix` | `unset` | bad_wifi | game set, 3,268 frames, 272/322 rollbacks, 0 mismatches |

All dual core, Null video, 2-minute rule, raw results in `run/qa/gpudet/`. In network sessions `gprb synctest: checksum differs from the first run` is not a symptom: a mispredicted first run differs from its resimulation by design (the passing runs above log 100-200 of them each, the cap). Workaround for an installed 0.1.28: put P+'s `ID-Project+ Netplay Launcher.ini` (in the fork's `Data/user/GameSettings/`) into `<User>/GameSettings/` on both machines; the session line then says `deterministic GPU thread true`.

## Phase 11: rollbacks no longer push the frames after them back

Monorepo `9ec95463` (with telemetry `be93d264`). Branch `netcode-pacing` in the fork's worktree `dolphin-netcode`.

**Symptom.** A real Unranked set between two nearby players (2026-10-08, the host's `dolphin.log`) rolled back on 26% and 40% of frames ("playable, but not as smooth as Slippi"). Harness sessions with the random macros roll back on 4-5%.

**Cause.** Region snapshots do not rewind the emulated ticks, so `CoreTimingManager::SetRollbackResimulating(false)` re-anchored the throttle at the presented frame after every re-run. Each rollback pushed that frame and every later one back by the re-run's wall-clock time (load, re-run frames, saves: about 4 ms for one frame on this PC). The peer that rolled back fell behind faster than time sync (at most -2%/+1%) could correct. The other peer then got its inputs later and rolled back more and deeper: a feedback loop. Brawlback's newest code (Nyx, 2026-10-08) restores the throttle reference after a load for the same reason; whole-machine loads rewind the ticks, so a plain restore works there.

**Fix.** `CoreTimingManager::BeginRollbackBurst` (called before every load) remembers the host time the timeline is due at; the presented frame after the re-run resumes there, skipping the ticks the re-run used. A re-run that fits into the frame's slack costs no time; a longer one is caught up as after any slow frame. `PPR_GPRB_OLD_THROTTLE=1` keeps the old behaviour. Also: the sync test's first-run comparison runs only in sync tests (it logged up to 200 WARN lines per online session), and the wait for the peer polls every ~100 us with the precision timer instead of `sleep_for(250 us)`.

**Telemetry.** Every 600 displayed frames and at the end, network sessions log a `gprb net:` line: rollbacks, re-run frames and depth, rollback cost, late frames (more than 2 ms behind the throttle's schedule), waits for the peer, frames ahead, time-sync speed, ping, jitter and bandwidth (GekkoNet), the local pad sample's age, the present interval spread, and "screen hitches" (presents that repeat or skip a refresh on a 59.94 Hz screen without VSync, averaged over four phases).

**Results.** `gprb_session.py` through netsim `typical` (40 +- 8 ms RTT, 0.5% loss), dual core, D3D11, 2-minute rule, Fox/Falco Battlefield, with a human-like input model (the stick changes every 1-3 frames while moving; scratch `busy_session.py`). Same build, the old behaviour by the environment variable. Raw: `run/qa/netcode/`.

| Run | Rollbacks (host / joiner) | Re-run frames | Depth avg / max | Frames ahead | Time-sync speed | Mismatches |
|---|---|---|---|---|---|---|
| old 1 | 9.6% / 13.8% | 1,053 / 1,629 | 1.7-1.8 / 5 | -3.2 .. 3.4 | at its limits (0.98-1.01) | 0 |
| new 1 | 7.3% / 7.1% | 553 / 532 | 1.05 / 3 | -0.4 .. 0.8 (one 2.2 at the start) | 0.993-1.002 | 0 |
| old 2 | 9.9% / 13.0% | 1,184 / 1,753 | 1.7-1.9 / 4 | -2.9 .. 3.0 | at its limits | 0 |
| new 2 | 8.0% / 6.8% | 454 / 378 | 1.05 / 2 | -1.2 .. 1.4 | 0.987-1.006 | 0 |

No waits for the peer in any of these runs. Screen hitches did not improve on this PC (old 10-12% of presents, new 12-13%; the present interval spread is 4-8 ms in every mode with two instances on one machine): the frame after a rollback is still shown late, and now the next one catches up. Orca 0.3.34's `PresentPacer` (present at a steady offset from each copy's VI time) was tried on top (`netcode-pacing` `0c98069d30`): spread 4.8-5.2 ms against 6.8-7.8, but hitches unchanged (12-13%), 2.9% late frames against 1.4%, and rollback costs up to 110 ms (the GPU thread sleeping before a present holds the CPU thread in dual core). Not merged.

Regression on main's build (`run/bin/main-9f8981ea`, with the ping line, music off and fake-completion): game set, 4,394 frames, 351/333 rollbacks (depth max 3/2), 0 mismatches; `0x90E60F34` read 0 on both peers during the match (1.0 on a build without the Music Off change).

## Phase 12: the Smashville desync (open issue 7)

**Symptom.** Smashville games of the online tests that differed from session frame 0: equal setup keys, the barrier passed, then the first RNG word different and nearly every confirmed checksum too, often with both games still reaching game set. Seen 2026-10-07 (`run/scratch/merge-unranked/`) and three times on 2026-10-08 (`run/scratch/bootflow-smashville-desync/`; the `ranked` worktree's `unr-a-0`/`unr-b-0` game 2 and `unr-a-2`/`unr-b-2`). In two of them the joiner logged `joiner took the host's fighter start points (0 1 2 3 -> 1 0 2 3)`: the two stage constructors had shuffled with different RNG states although both peers had logged the same seeds before.

**Cause: the stage music, not the clock.** When the match scene starts, the game picks the stage's song from P+'s tracklist (`PlayID[...] Index[...]` in the log), normally just before the session seeds the RNGs at the loop top. In every failing pair one peer's first pick was invalid (`PlayID[0] Index[261]`, `[6F54] Index[248]`, `[7] Index[242]`: indexes far past Smashville's 16 tracks, from whatever that machine had loaded before), and that peer picked again after the seeding (`PlayID[F000] Index[0]`, Animal Crossing's Title), drawing from `g_mtRand` before the stage was built. The other peer did not. So the start-point shuffle in stMelee's constructor and everything Smashville builds with `g_mtRand` while it loads started from different states; the barrier's copy of the host's RNG and start points comes after all of that. (The invalid pick itself: P+'s hidden song in Smashville's list, 6.2% of its draws; fixed 2026-12-22 in the plugin, docs/design/music.md section 1.1.) Different songs alone do no harm: passing runs had them too, picked before the seeding. With `PPR_GPRB_RNG_LOG`, passing runs' `mtRand` calls from the seeding to the session start were identical on both peers (one call between the seeding and the constructor, `sora_scene` `0x806D1D4C`).

**Fix.** At stMelee's constructor (the HLE hook from Phase 8) the session now seeds the three RNGs again when it has seeded at the loop top already: `gprb: match N RNG seeded again at the stage's construction (was ...)`. The `was` values show any draw made on one machine only. The object serial counter is not reset there (objects made since the loop top keep their serials). Network mode only, as before.

**Verification.** `PPR_GPRB_TEST_RNG_SKEW=1` (tests only) moves the joiner's `g_mtRand` on right after the loop-top seeding, as the second song pick does. `test_unranked_pairs_strangers_on_a_server_stage` with it, game 1 on Smashville:
- without the fix: desync from frame 0 (2,024 of 2,033 confirmed checksums), both games at game set: the failure as seen;
- with the fix: 3 of 3 passed (`fix1`-`fix3`), the joiner's `was` word different from the host's, then identical.

Without the variable, before the fix: 7 of 7 passed with `PPR_GPRB_RNG_LOG` (`ua1`-`ua4`, `ub1`-`ub3`, two at a time); the failures need the stale first pick, which these runs did not hit.

Final runs with the fix and the `-Oz` plugin (with the colour clash shades, `docs/game-code.md` §11; raw `run/scratch/sv-runs/`): the skewed test again (Smashville and Dream Land, 0 mismatches), `test_online_unranked.py` 3 of 3 (Unranked: Dream Land 4,121 frames, Smashville 1,304; Direct: Dream Land, then the loser's Final Destination; 0 mismatches each), and `test_online_ranked.py` (a 2-0 set, 0 mismatches, rated; an earlier 2-1 run played clean and only tripped two stale test assertions from the `ranked` merge, fixed: an instance name and the server's `game reported` log line).

## Phase 13: the deterministic GPU thread only during sessions

**Symptom.** Client 0.1.32 (2026-10-09): the menus and the character select felt sluggish ("the cursor moves a bit slow"). With `GPUDeterminismMode = none` the same install felt better.

**Cause.** Phase 10 made `fake-completion` the default and shipped it in `Sys/GameSettings/ID-Project+ Netplay Launcher.ini`, so the deterministic GPU thread ran all the time, menus included. Before that, installs ran `auto`, i.e. without it outside netplay and movies.

**Fix.** The default is `auto` again and the shipped INI no longer sets the mode. In this fork `auto` also means the deterministic GPU thread while a gameplay rollback session runs: `FifoManager::SetRollbackSessionDeterminism(true)` at the top of `StartRunning` (on the CPU thread, at the session's frame 0, before the first `SaveFrame` takes the base snapshot), `false` in `EndRunning` (after `EndRegionMode`). The switch makes the GPU thread idle first (`SyncGPU`, `FlushGpu`), then pauses its loop as `PauseAndLock` does (`EmulatorState(false)`, `Wait`), so a wakeup from another thread cannot run the FIFO while the mode flips, and calls `UpdateWantDeterminism`. Only the FIFO mode changes: Dolphin's "want determinism" (IOS, JIT FMA) is untouched, so there is no mid-game JIT change. An explicit `fake-completion` still keeps it on everywhere; an explicit `none` still logs the Phase 10 error at session start.

Machine state outside the region set at the switch (a pending CP interrupt, a partial command left in the FIFO) can differ between the peers, as it already did with different menu paths; what rollback keeps equal is the region set, and the checksums compare it from the first frames.

**Verification** (a clean worktree with only this change, `--gpu unset` = the install's default, 2-minute rule): `typical` dual core, 2 matches in a row (the mode off between them, on again): game set both, 0 mismatches; `bad_wifi` dual core, 2 matches (343/339 and 735/754 rollbacks): game set both, 0 mismatches; `typical` single core (the switch does nothing): game set, 0 mismatches. Both peers logged `deterministic GPU thread true` at every dual-core session start.

## Phase 14: sound through rollbacks

**Symptom.** At high ping, sound effects cut out during rollbacks and sound odd.

**Causes.**
1. **The sound system ran through resimulated passes.** Brawl's sound system is outside the region set (Phase 5), so it plays on through a rollback. Every resimulated frame still moved every voice and the music forward and woke the game's sound thread (envelopes, fades), and `AudioCommon::SendAIBuffer` dropped those samples (`15de378723`). So every rollback of N frames cut N × 16.7 ms out of every playing sound, and a sound that only the corrected input starts lost its first frames.
2. **Resimulated stops killed sounds that had not started yet.** `sndSystem` keeps its own 32-slot table of playing sounds (`sndSystem+0x2D4`, 0x20 bytes each, outside the set). A resimulated pass that calls "stop every SE of this owner" (`0x800765B0`) or `playSE`'s same-id restart stops the sounds that the first runs of this frame and later frames started. In the timeline being re-run, those sounds do not exist yet. The dedupe (Phase 6) then finds them gone and does not start them again. Seen in a trace: a 170 ms sound cut after 12 ms, started again from its beginning a rollback later, then cut again. In a rollback-every-frame test this happened to 51 of 1,284 resimulated sound starts.
3. **Mispredicted sounds were stopped with `Stop(0)`**, mid-waveform (a click).

**Fix (gameplay sessions only).**
- **The audio clock waits for resimulated passes** (`CoreTimingManager::SetRollbackAudioWaits`, set by the session). `SystemTimers::AudioDMACallback` waits out a pause instead of running the audio DMA. With no DMA there is no AI interrupt, no AX frame (no mix, no voice moves) and no wake-up of the sound thread, so voices, envelopes, fades and sequences all wait. The audio advances only with the presented frames, as the console's does on Slippi, where rollback re-runs the game's frame inside one emulated frame. A rollback pauses every sound instead of cutting a piece out of it, and a sound that only the corrected input starts is heard from its beginning, at most the rollback's depth late. `SendAIBuffer` no longer drops samples during resimulation in this mode: whatever plays then belongs to the presented timeline. The full-memory rollback (`RollbackManager` without region mode) rolls the sound system back and keeps the old drop.
- **How long the pause is.** Each resimulated pass adds one field when it starts, so the pause lines up with the passes. When the pass ends, its measured length replaces that field only if it differs from a field by more than 10%: lag frames run about 1.9 fields, and the frames that catch up after them 0.29 or 0.82. Smaller differences are not frame lengths. The first pass after a load is about 0.5% short, and the presented pass after it is that much longer (per position in an update: 0.9948, 1.0000, 1.0000, 1.0051 fields). Each rule was checked against the ideal (an update's length minus the ground-truth length of the frame it presents, from a `--no-rollback` trace), as cumulative error in fields over a minute of rollback-every-frame updates:

| Pause per resimulated pass | Mario/Marth FD (733 updates) | 4 players BF (2,232 updates) |
|---|---|---|
| while the pass runs (its measured length) | -3.76 (drift: sounds 26 AX frames late after 20 s) | -14.7 |
| one field | 0.002 | -6.0 (steps at lag frames) |
| measured length rounded to fields | 0.002 | +6.0 |
| one field, measured length if more than 10% off (**used**) | 0.002 | -0.16 (never more than 0.22 off) |
| field boundaries that fall in resimulated passes | no drift, but the pause no longer lines up with the passes (waveform match 0.68) | |

- **Resimulated stops of sounds that have not started yet are ignored.** `GprbSoundStopHook` replaces `nw4r::snd::detail::BasicSound::Stop` (`0x801BC684`, shared by every sound type) and asks `Gprb::Session::OnSoundStop`. In a resimulated pass, a sound that an earlier run of this frame started and this pass has not started yet (`snd_remaining`), or that a later frame started, keeps playing. If the corrected run does not start it, it is stopped at the end of its frame like any other mispredicted sound. New status counter: `sound_stops_ignored`. One Stop always goes through (bug report #961): the allocators' own (`detail_Alloc{Seq,Strm,Wave}Sound`, known by `r4` 0, `r21` the sound and `r26` the instance manager, which both engines have). With every slot of the pool in use they stop the lowest-priority sound and look again until a slot is free, so an ignored Stop there hung the game for good. That sound is lost, as in a first run, and its own start in the re-run gets "no channel"; counter `sound_stops_for_slot`.
- **Mispredicted sounds fade out over 3 frames** (`SND_STOP_FADE_FRAMES`) instead of `Stop(0)`.
- `PPR_GPRB_RESIM_AUDIO=advance` keeps the old behaviour, for A/B runs.

A first version froze only the AX voices (DSP HLE) during resimulation. That left two problems. The game's sound thread kept running (envelopes and fades went ahead of the waveforms). The guest plays each mix one AX frame later, so the first AX frame after a re-run was silence and the last one before it was dropped. Replaced by the paused audio clock.

**Verification.** `gprb_mispredict.py --dump-audio DIR` copies the DSP dump (what a player hears) of each run. `harness/tools/gprb_audio.py` compares a rollback run with the `--no-rollback` ground truth of the same recording. It reports the waveform match per half second (strict: a sound 3 ms early drops it), the drift, and band levels (32 bands, 32 ms windows, ±32 ms tolerance): the median difference in dB and the share of loud moments more than 6 dB quieter (cut off) or louder (doubled). The countdown fixtures play no song after loading (Phase 20; not, as first written here, a harness without music), so these are sound effects only. Every run below is a misprediction test, `distance` 4: every frame is rolled back and 3 frames are re-run, far more than a session. Gameplay traces were identical to the ground truth in every run, old and new.

| Fixture (3,600 frames, dual core) | Input | Old: cut off / doubled / median diff | New: cut off / doubled / median diff | New waveform match |
|---|---|---|---|---|
| Mario/Marth FD | no misprediction | 22% / 2.2% / 5.5 dB | **0.03% / 0% / 0.0 dB** | 1.00 (sample-exact) |
| Mario/Marth FD | both ports mispredicted every frame | 21% / 2.4% / 5.5 dB | 0.19% / 0.40% / 0.23 dB | 0.96 |
| 4 players BF (Zelda, ICs, Olimar, Peach) | no misprediction | | 0.19% / 0.03% / 1.3 dB | 0.77 (3 ms offset) |
| 4 players BF | all ports mispredicted every frame | 58% / 0.6% / 9.8 dB | 0.19% / 0.38% / 1.5 dB | 0.76 |
| Ice Climbers/Charizard FD, items (`ics-cd`) | both ports mispredicted every frame | | 0.08% / 0.05% / 0.03 dB | 0.97 |
| Peach (`peach-cd`) | both ports mispredicted every frame | | 0.08% / 0.16% / 0.0 dB | 0.99 |
| 2v2 Smashville (R.O.B./Wario vs Bowser/Peach) | no misprediction | | 0.03% / 0.03% / 0.01 dB | 1.00 |
| 2v2 Smashville | all ports mispredicted every frame | | 1.4% / 0.38% / 0.71 dB | 0.83 |
| Mario/Marth FD, **single core** | both ports mispredicted every frame | | 0.19% / 0.27% / 0.23 dB | 0.96 |

The 4-player match drifts by at most 3 ms over the minute (against -99 ms with a field per pass, and +200 ms with rounded lengths). Its waveform match stays below 1 because of that offset, which nobody hears. With misprediction, the remaining differences are the expected ones: a sound only the corrected input starts plays up to 3 frames late, and a sound only the mispredicted run started is heard for a frame, then fades.

Network sessions (`gprb_session.py`, two independently booted instances, dual core, 2-minute rule, Fox/Falco Battlefield): `typical` game set on both, 2,132 confirmed checksums, 0 mismatches; `bad_wifi` (435 rollbacks, up to 6 frames deep, 317 waits for the peer) game set on both, 4,398 checksums, 0 mismatches; both peers' traces identical. Raw: `run/qa/sfx/`.

**Not measured here:** music (absent from the fixtures; measured in sessions in Phase 20), and listening. The numbers say the cut-outs are gone, but ears on an unmuted session should confirm it.

## Phase 15: "desync at frame 0" after offline 4-player Versus (staging, 2026-10-10)

**Symptom.** Staging (Mac host, Windows joiner, a room's 1v1): game 8 ended at once with `gprb: desync at frame 0 (local 22c43180, remote d0526b01)`; equal setup keys, the barrier passed, the same RNG seeds, the same song-independent loads in the countdown. Game 7 between the same two machines ran 4,327 frames clean. Between the two games the Windows player had played offline 4-player Versus matches.

**Cause: the confirmed checksum read fighter entries the match does not use.** `ftEntryManager` (0x80624780) keeps 9 entries; a match fills the first n in port order. When the next match has fewer players, Brawl frees the extra entries (`m_entryId` = -1) but leaves their player number (+0x58) and instance index. `ReadFighterFields` (the session's per-frame checksum, `FrameChecksum`, and the game results) took every entry with a player number below 4, so after a 4-player match a 2-player match's entries 2 and 3 counted as P3 and P4, with stale owner and fighter pointers: on that machine only (a machine that never played 4 players has 0xCCCCCCCC there). Measured with one instance (a 4-player Versus match, then a 2-player one): entries 2 and 3 read `entry_id 0xffffffff, player 2 / 3, instance 0`. Neither the platforms (a Mac/Windows `xplat_trace.py` run on Smashville and two Mac/Windows gameplay sessions on Smashville, fixed and host clocks: identical through game set) nor the costumes (a Windows/Windows mirror match, Game & Watch costume 2 on both, Smashville: clean) were involved.

**Fix** (`GameplayRollback.cpp ReadFighterFields`): only the match's own entries count: the first n, n = the players in the match's setup (`gmGlobalModeMelee`, human or CPU), each for a port the setup has, never a freed one (entry id -1), the first entry for a port winning.

**Test.** `harness/tests/test_online_mirror.py::test_direct_after_an_offline_four_player_match`: A plays offline 4-player Versus, then a Direct game with B. Before the fix: both end at once with `desync` (`desync at frame 0`, as in staging); with it: game set on both, 652 confirmed frames, 0 mismatches. (Rollback's whole-machine `CalculateDesyncChecksums` still hashes entries 0-3 by index: the netplay fallback boots both machines together, so their tables are the same.)

## Phase 16: a rollback while the session waits ran the game a frame ahead (prod, 2026-10-10)

**Symptom.** A 3-player room on the released client (0.1.42; Ganondorf, Wolf, Bowser; the host's `dolphin.log`): game 2 on Delfino's Secret ended with `desync at frame 1572 (local 7e66b330, remote f440d99a)` and `desync at frame 1573 (local cdd2a8f9, remote 7e66b330)`, and the next game, on FD, with `desync at frame 3`. The game before it with the same three players ran 11,924 frames clean with 0 waits for a peer. The two that desynced had waits (11, and 3 of up to 628 ms) and a rollback of 7 frames, the whole prediction window. The checksum (`FrameChecksum`) includes the game frame, so the peer's checksum of session frame 1573 being ours of 1572 means one machine's game ran a frame more than its session counted.

**Cause.** When GekkoNet cannot advance (one player's input is missing beyond the prediction window) and a rollback is due, `HandleRollback` gives the load and the resimulated frames up to the last frame run, and the normal advance after them fails: the update has no new frame. That happens when one peer's input corrects a prediction while another peer's input is still missing, so with 3-4 players (in a 1v1 the input that ends the wait usually comes with the correction). `ProcessGekkoUpdate` counted the load's distance from the frame before the update's last advance, assuming the last advance is a new frame. In this case it is the last frame run, so the load went one frame short (or did not load at all for a load one frame back) and the resimulation ran on a state one frame ahead.

**Fix** (`GameplaySession.cpp ProcessGekkoUpdate`): the distance counts from the frame the newest ring slot holds, the last frame run (`s.current_frame` before the update).

**Test.** `gprb_session.py --ports 1,2,3 --chars ganondorf,wolf,bowser --stage final_destination --preset awful --cpu dc --delay 3 --frames 3600`. Old build: all three end with `desync` at session frame 52 (P1 and P3 `e6e09612`, P2 `0a20773a`). Fixed: 3 of 3 runs clean, about 5,200 frames each, rollbacks up to 7 deep, 0 mismatches between the three (`run/scratch/desync-3p/`). The `bad_wifi` preset does not hit the case (no waits).

## Phase 17: stutter online, not offline (prod, 2026-10-10)

**Symptom.** A prod set with halfjaw (52-100 ms RTT): "stuttery, microstutters all the time, choppy", visible, only online; local Versus is smooth. The netcode was fine (16% of frames rolled back at depth 1, 0 desyncs, 1-4 late frames per 600), but the presents were not: interval sd ~7 ms and 1,368 screen hitches in 5,655 frames (24%).

**Cause.** This fork presents with Immediate XFB and Rush Frame Presentation: a frame is shown when the GPU thread runs its XFB copy, and the CPU sleeps once per frame, at the first throttle (an SI poll) after the GPU thread presented. In a session the GPU thread is deterministic: it gets the FIFO only when the CPU thread reads it, so the present raced the racing CPU, and the first poll after it changed from frame to frame. `PPR_PRESENT_LOG` traces (two windowed instances, `--platform win32`; headless instances never present) showed two modes alternating every 4-7 frames:

- the sleep at a poll just after the XFB copy, before the session's loop top (which reads the local pad): the next frame then ran from its input to its copy in ~2 ms;
- the sleep at a poll after the next frame was rendered: that frame waited ~10 ms before its copy, its input already read.

Brawl's copies are exactly one VI field apart in emulated time (16.683 ms, sd 0.17), so the presents took the poll's drift: the CPU's lead over the copy's due time went 11, 12, 13, 14 ms and snapped back, one frame in ~6 shown 2-4 ms late, and the local input's age at the present jumped between ~2 and ~15 ms. Rollback re-runs (~4 ms a frame) added more. Offline the GPU thread is not deterministic and sees the copy as soon as the CPU writes it.

Not the fix: Dolphin's Smooth Early Presentation (an earlier headless A/B was a no-op, the presenter returns before its sleep when headless); throttling at the loop top to its own due time (the loop top's emulated position against the copy varies with the frame's work: 36% hitches); a wake-up anchored to the previous copy plus a field minus an adaptive lead (better on one peer, frames bunched on the other).

**Fix** (`[Core] RollbackPresentPacing`, default on, active while a session runs with Immediate XFB and Rush in single core or deterministic dual core):

- `CoreTimingManager::OnPresentedXFBCopy`: the CPU thread re-arms Rush's throttle when it sends a presented XFB copy (the FIFO preprocessor in deterministic dual core, the copy itself in single core) instead of the GPU thread at its present. The sleep is then always at the first poll after the copy: VI-locked, before the loop top, and every frame runs from its input to its present in one go.
- `PresentStats::PresentHoldUntil`: the presenter holds each paced frame until its copy's due time (throttle clock, taken with the copy decision) plus the 95th percentile of the last 120 frames' arrivals after theirs, at most 8 ms. A frame that rolled back comes ~4 ms late; the hold keeps the presents a field apart and shows only the rare slower frame late. A rolling window rather than a quantile tracker: after a stall the tracker stayed high for ~30 s. Arrivals a field or more after the window's median are stalls and left out of the percentile ([bug report #314](#a-pc-that-hitches-no-longer-holds-every-frame-8-ms-bug-report-314-2026-11-18)).
- The `gprb net:` line reports the holds: `held N (avg X ms, max Y ms)`.

**Results.** `gprb_session.py --cpu dc --video D3D11 --platform win32 --minutes 2`, Fox/Falco Battlefield, off (`--config Dolphin.Core.RollbackPresentPacing=False`) and on back to back, both peers, match frames only (raw: `run/scratch/pacing/ab-*`):

| Link | Presents > 2 ms off a field | Screen hitches | Local input to present (median, p90) | Rollbacks |
|---|---|---|---|---|
| typical (40 +- 8 ms), off | 17.3%, 17.7% | 7.8%, 8.2% | 15.0, 18.2 ms | 94, 97 |
| typical, on | 2.1%, 2.5% | 1.4%, 1.1% | 3.9, 5.7 ms | 24, 19 |
| cross_country (80 +- 5 ms), off | 29.3%, 29.3% | 13.4%, 13.3% | 14.8, 18.7 ms | 385, 368 |
| cross_country, on (shorter match) | 3.3%, 2.8% | 1.7%, 1.7% | 6.1, 8.1 / 5.7, 6.8 ms | 243, 248 |

The holds averaged 2.0 ms (typical) and 3.5-4.0 ms (cross_country). 0 mismatches in every run; a single-core session ran clean (present sd 1.8 ms); `test_online_unranked.py` 4 of 4 on the final build. "Late frames" now count more (the rollback re-run comes after the frame's one sleep); they no longer delay the presents beyond the hold.

## Phase 18: a ranked set in slow motion; time sync as Slippi's (prod, 2026-10-10)

**Symptom.** Two ranked sets, Drsmsh (host, i7-10700KF, 0.1.47) against Knuckles Main, both in the US, 100 ms round trip, input delay auto (1-2 frames): "terrible connection, super laggy". Only the host's `dolphin.log`. All four games ran at 36.8-37.6 frames a second, 62% speed (the recording's timer: 5.06 s of game time in 8 s). Every 600-frame window: 40-64% of frames rolled back, 5.2 deep on average (max 7), each rollback 28 ms; 85% of frames late, up to 140 ms behind the throttle (past MaxFallback, so the time was dropped); the host 4-6 frames ahead the whole game with the speed at its floor (0.98); GekkoNet's ping 130-400 ms against 100 ms before the game; 0 desyncs.

**Reading.** Two equal machines cannot stay 5 frames apart: the one behind rolls back little and would catch up within a second. So the peer did not run faster than ~37 frames a second, and the host spent its spare time on ever deeper rollbacks until it ran no faster either (91 s of re-runs in a 177 s game). The peer's log would say why it was slow; it was not available. Locally at the same latency (netsim `cross_country`, D3D11, both at full speed) a session runs at 60 frames a second, 0.15 frames ahead, depth 2.3, 8.4 ms a rollback; with the joiner capped at 62% (`--config-b Dolphin.Core.EmulationSpeed=0.62`) the host sits at the prediction window (6.96 ahead) and waits instead, since the test macros change their input rarely. The presenter's hold (~7.3 ms) is the same in both, so it is not the cause.

**What time sync did.** After the first 120 frames (`HardTimeSync`, Slippi's start-of-match halts) only a speed nudge: the peer ahead up to 2% slower, the peer behind up to 1% faster. A nudge cannot move a PC that is already behind its own schedule, and nothing else pulled a peer back that had fallen behind. Slippi (`refs/slippi-dolphin`, `CEXISlippi::shouldAdvanceOnlineFrame`) took its mid-game halts out in 2023 ("less halts means less dropped inputs") and has the peer behind catch up instead.

**Change** (`UpdateTimeSync`, `CoreTimingManager::AdvanceThrottle`), Slippi's numbers, the gap being GekkoNet's frames ahead (Slippi's `CalcTimeOffsetUs` in frames), checked every 30 frames:

- speed: none within -250 us .. +8 ms; ahead, up to 0.5% slower (all of it at 3 frames); behind, up to 1% faster (at 3 frames);
- after frame 120, a peer more than a frame and 10 ms behind runs up to 3 catch-up frames, one every 5 frames. Slippi's game loops twice in such a frame; here the frame skips its wait (the throttle's timeline moves a frame earlier), which comes to the same;
- the start-of-match halts use Slippi's rule (more than 10 ms ahead: the frames ahead rounded up, at most 5);
- the `gprb net:` line gives each window's wall time and frames a second (`600 frames in 10.0 s (60.0/s)`) and its `catch-up frames`; a catch-up frame does not count as late.

It does not make a peer that cannot keep full speed any faster (the prod set would still have run at ~37 frames a second): catch-up needs spare time on the peer behind, as in Slippi.

**Results** (`gprb_session.py --cpu dc --delay auto`, Null video, below-normal priority with a game running on the same PC; raw `run/scratch/timesync/`):

| Run | Frames a second | Frames ahead (host) | Catch-up frames | Rollbacks host / joiner | Mismatches |
|---|---|---|---|---|---|
| `cross_country`, the joiner frozen for 0.5 s seven times (six in a row) | 60.0 outside the freezes | 0.1-0.4 (+-2.5 right after a freeze) | 0 (the throttle's own catch-up closed each gap) | 375 / 378 | 0 of 6,907 |
| `typical` (regression) | 59.9-60.0 | 0.07-0.15 | 0 | 305 / 305 (depth max 2) | 0 of 6,282 |
| `cross_country`, the joiner at 97% speed | 59.7 | 1.57 avg, max 2.5 | 60 on the joiner (about 14 per 10 s) | 283 (depth 2.9) / 45 | 0 of 2,755 |

With the joiner at 97% and only the speed nudge, the joiner (at most 1% faster) falls behind until the host waits at the prediction window; with catch-up frames the gap holds at ~1.5 frames, just under the catch-up threshold.

## Phase 19: the present hold slowed a PC with no slack (prod, 2026-10-11)

**Symptom.** sarahkitty (host) against L1M3DUDE (i5-10300H laptop, 8 GB, GTX 1650 Ti, 0.1.51), 100-130 ms round trip, input delay 2 (auto): laggy, frame drops. Both peers' logs.

**Reading.** The joiner ran at 58.2 frames a second and every one of its frames was behind schedule (11,639 of 11,642, ~125-158 ms: Dolphin's MaxFallback), also in windows with no rollback at all. Its 972 catch-up frames did nothing (a catch-up frame skips a wait the PC never had), so it stayed 3.4 frames behind for the whole game. The host paid: rollbacks 5.35 deep on average, 481 waits at the 7-frame window (3.1 s), 1,547 screen hitches. On the joiner the present hold (Phase 17) held 94% of the frames, ~7.6 ms each, close to HOLD_MAX: behind schedule, the arrivals after the due time spread widely, so the 95th percentile sat ~8 ms above the frame at hand.

**Cause.** The hold sleeps on the GPU thread before the present. In deterministic dual core the CPU thread waits for the GPU thread to finish its work (`FifoManager::SyncGPU`), so a hold the CPU does not cover with its own throttle sleep stalls the emulation. A PC with slack hides it in that sleep; a PC without slack loses it on every frame.

**Test** (the joiner's `[Core] RollbackPresentPacing = False`, same matchup and link):

| | Pacing on (game 1) | Pacing off (game 3) |
|---|---|---|
| Joiner frames a second | 58.2 | 59.9 |
| Joiner late frames (not after a rollback) | 11,394 of 11,396 | 2,063 of 7,215 |
| Frames ahead (host) | 3.79 | 0.17 |
| Host rollback depth / waits | 5.35 / 481 | 1.97 / 5 |
| Host screen hitches | 1,547 (13%) | 179 (1.4%) |
| Joiner screen hitches | 1,587 (14%) | 2,732 (21%) |

The player: "SUPER playable". Without the hold the joiner's own presents are uneven again (Phase 17's stutter), which the fix keeps for PCs with slack.

**Fix.** A hold never exceeds the CPU's slack: the throttle's sleep between the previous presented XFB copy and this one (`CoreTimingManager::TakeThrottleSleep`, taken with the copy decision, `CopyDecision::slack`). A PC behind its schedule never sleeps there and is not held; a PC with slack holds as before. Not yet measured in a session with a CPU-limited peer.

## Phase 20: music on, and attempts to desync with it (2026-10-11)

Music was off by default (`[NetPlay] BrawlMusicOff`, P+'s `[P+] Music Off` patch: 0 into the music volume float `0x90E60F34`, outside the set). The question: is music a sync or sound risk under rollback, or could it simply be turned on? (Answer: turned on. Since this phase the setting is `[Online] Music`, default on, the launcher's Settings → Game → Music; off applies the same patch. Runs below used the old key.)

**The harness has always streamed music.** Phase 14's note that the harness plays no music was wrong: `SDStreamOpen Failed: …/X02.brstm` is a vanilla Brawl song (`X`/`W`/`Z` ids, read from the disc instead), and SD songs open as `SDStreamOpen (slot:1): /Project+/pf/sound/strm/Melee/Break the Targets.brstm`. The Music Off patch only zeroes the volume: the song is picked, opened and streamed either way, so every session since Phase 4 has run the music stream, silently. A music-off session's dump has near-silent stretches (up to 51% of 100 ms windows in a 10 s block, the menus); a music-on dump has none.

**The countdown fixtures (`run/qa/gprbw/*-cd.sav`) play no song after loading:** music-on and music-off dumps of `fd-cd.sav` are identical (match 1.00). Music has to be tested in sessions that boot to the match.

**Tools.** `gprb_session.py --sd-a/--sd-b LOCAL=SD_PATH|-SD_PATH` patch one peer's SD card only; with `--config Dolphin.DSP.DumpAudio=True` each peer's DSP dump is copied to `--log-dir`. `gprb_mispredict.py --config` passes `-C` overrides. `tools/sdcard/tlst.py` writes a one-song tracklist (to force a song; patch both `tracklist/` and `netplaylist/`).

**Desync attempts.** Fox/Falco, dual core unless noted, 1-minute rule, music on (`--config Dolphin.NetPlay.BrawlMusicOff=False`); raw `run/qa/music/mx/`:

| Case | Link | Songs (host / joiner) | Confirmed checksums | Mismatches |
|---|---|---|---|---|
| both on, stock tracklists | typical | X04 (disc) / Break the Targets (SD) | 3,578 | 0 |
| both on | bad_wifi | X04 / Break the Targets | 1,544 | 0 |
| joiner music off | bad_wifi | X04 / Break the Targets (silent) | 2,043 | 0 |
| forced different songs (one-song tracklists) | bad_wifi | Final Destination (9.6 MB) / Break the Targets (1.5 MB) | 3,578 | 0 |
| joiner's song file missing | bad_wifi | Final Destination / `Nope/Missing Song` (open failed, silence) | 3,578 | 0 |
| one-song tracklist against the stock 11-song one | bad_wifi | Final Destination / Break the Targets | 3,504 | 0 |
| Smashville, joiner's clock Saturday 21:00 | bad_wifi | K.K. Cruisin' / Remix 10 | 2,992 | 0 |
| three consecutive matches (stale tracklist state, Phase 12) | typical | different on each | 3,578 in each (BF, FD, Smashville) | 0 |
| single core | bad_wifi | X04 / Break the Targets | 3,578 | 0 |

Every run reached game set on both peers with identical traces. The forced-song runs show 0 `io_waits`: song streaming does not go through `gfFileIOManager` (whose queues are in the set), and the stream buffers are outside the set (different songs, equal checksums). In the one-song-against-stock run both instances froze for 2-3 s at the same wall-clock moments (a 2.3 s rollback on the host): the PC stalled, not the session.

**What rollback does to the music.** Both peers forced to the same song in the same match, so the joiner's dump differs from the host's only by rollback artefacts; each 0.5 s window of the joiner's match is located in the host's dump (normalized cross-correlation, 8 kHz):

| `bad_wifi`, ~150-380 rollbacks per peer, max depth 4-6 | Joiner's lag behind the host over the match | Window match |
|---|---|---|
| paused audio clock (Phase 14, the default) | constant, -18.534 s from first window to game set | 0.57-1.00, most > 0.8 (the dips are sound effects) |
| `PPR_GPRB_RESIM_AUDIO=advance` (rollbacks cut the re-run's span out) | wanders, -18.05 to -17.24 s (0.8 s lost over 40 s), outliers | ~0.45 |

So with the Phase 14 audio clock the music plays through rollbacks without a skip; the old behaviour cut every rollback's span out of it, which is what continuous music makes audible. Clips: `run/qa/music/listen/` (1 and 2: the same match on both peers; 3: the old behaviour).

**Not covered:** host audio underruns (the dump is the mixer's input, so a slow PC that starves the audio backend is not in it); stages whose music changes mid-match with gameplay (WarioWare's microgames; not in the harness's stage list, not P+-legal); listening on an unmuted real session.

## Phase 21: rollback from the countdown, input from GO (2026-10-12)

**Symptom** (the user's, from players): a long stutter right after GO in every online game; moves done on GO (a Din's Fire) came out late.

**Cause.** GO is game frame 214: offline (P+ v3.2, a 1v1, `harness` stepping frame by frame), a held stick first changes P1's action at frame 214 and `stOperatorRuleMelee.m_isStart` is 1 from 215. The rollback started at `start_frame` 240, chosen as "after GO": from 214 to 240 every port read the countdown's neutral input, so the first 26 frames of play (0.43 s) took no input, and then the start barrier's hitch came on top (the base snapshot of the region set, about 15-30 ms; the deterministic GPU thread switched on; the barrier's round trip: 50-60 ms in all at 66 ms ping).

**Change.** `DEFAULT_START_FRAME` 120 (`GameplaySession.h`), for sessions, sync tests, the harness commands' default and the tools. Why 120: the countdown's loads into the set (item preloads, Pokémon and Assist Trophies, each fighter's HUD portrait) end at about game frame 95 (the last fighter is created at frame 92 for 2, 3 and 4 players: ports at 2/32/62/92, a 1v1 at 2/92), and the IO wait still waits out a read in flight before the base snapshot; 120 leaves 1.5 s of countdown before GO, so the hitch falls inside the countdown and time sync has settled by GO. The frames from 120 cover the last fighters' entrance animations (the second fighter of a 1v1 enters from frame 92 to 211), never rolled back before. `start_frame` is part of the setup hash (`SetupHash`): peers that would start on different frames fail the first barrier ("match setup differs") instead of desyncing.

**The 3-4 player countdown.** The first barrier let a joiner go on RTT/2 after its own apply; with 3-4 players one that reached the match first started its countdown up to 2 s before the others and stood that long at the start barrier (`run/qa/integration/ffa4-drop`: 952 and 2,219 ms; before this phase right after GO). A joiner now also waits until every other joiner has applied (their state reaches it directly) and goes on no sooner than the slowest round trip's half after its own apply.

**Verification** (Dolphin `run/bin/startframe-120`, region set gp-v22, raw `run/qa/startframe/`):
- **Input at GO, online** (`gprb_session` typical, dual core, P1 holding right from the session's start): P1 first moved at game frame 215-216 on both peers (offline 215); at `--start-frame 240` not before 240 (255 in that run). Both 0 mismatches.
- **The hitch** (`PPR_PRESENT_LOG`, D3D11, typical, dual core): one 64-69 ms present 2 s into the countdown (start barrier 43-51 ms); at 240 a 48-59 ms one 4 s in, after GO. The other spikes over 50 ms 3-5 s into play are in both runs (two instances on one PC).
- **Sync-test sweep from frame 120** (`gprb_sweep run --groups mirror,stage,items --start-frame 120 --minutes 1`, distance 7, every frame rolled back): 58 of 58 pass, every one also identical to its no-rollback ground truth through game set (3,700+ frames each): every character as the last to enter (mirrors), every legal stage, items. Four item runs first compared only 3-134 frames: the harness fetched a trace after the frame counter had restarted past game set (an old race, also in `run/qa/sweep3`), under a parallel staging build; run again, all compared in full.
- **Sessions:** typical dual core (3), lan single core, all 0 mismatches and identical traces; 4 players typical dual core: before the barrier change 6,452 frames 0 mismatches with two players at the start barrier 990 and 1,019 ms; after it all four countdowns started within 12 ms, start barrier 35-58 ms, 6,574 frames 0 mismatches.
- **bad_wifi** dual core: to game set, 0 mismatches on 1,924 confirmed frames, about 200 rollbacks per side; start barrier 91-132 ms, in the countdown.
- **Online harness** (the plugin, the local server): `test_online_unranked.py` (server stage, pause quit), `test_salty_runback.py` (2), `test_rooms_game.py` `test_room_three_players_teams` (0 mismatches), `test_room_four_players[three-with-a-gap]`, `test_room_player_quits_with_lras` (both): passed. `test_room_four_players[four-long-names]` first hit login and probe timeouts while other sessions ran their harnesses (it failed on the previous build, `run/bin/main-a`, in the same conditions); run alone it passed: 4 players to game set, 0 mismatches on 643 confirmed frames.

## Phase 22: following a peer that cannot keep full speed (prod, 2026-10-12)

**Symptom.** IMPY (host, Ryzen 7 9800X3D) against seimi (Core i3-7100U laptop: 2 cores at 2.4 GHz, 8 GB, HD 620; input delay 2 set), 92 ms round trip (110 in game), 4 games, 0.1.63: "felt HORRIBLE". Both peers' logs.

**Reading.** The laptop missed its schedule on every frame of every game it played that day (18 games, 4 opponents: 99.8-100% late, only 1-20% of them after a rollback; 9,327 of 9,330 late in a game with 0.8% rollbacks), at 54-59 frames a second; a rollback cost it 15-19 ms at depth 1.2. Its catch-up frames (up to 899 a game) did nothing (Phase 19: no wait to skip). So it stayed 2-5 frames behind, and the host paid: in its worst windows 4.5-6 frames ahead with the speed at its 0.995 floor, rollbacks 5.7-6.5 deep at 14-16 ms (on a 9800X3D: about 2.2 ms per re-run frame, `0.65 + 2.23 x depth` over the 5 games), 54 frames a second and 190 screen hitches per 10 s; in its good windows (1.5 ahead) depth 3, 6.6 ms, 59.6 frames a second. GekkoNet's frames ahead is the frame gap itself (each side's advantage subtracts its own delay; the delays cancel in the halved difference), so the host's +5 is the laptop's -5.

Beyond (one-way latency - the fast peer's delay) frames, the gap is pure waste: the slow peer's rollbacks are already 0 (its depth is about one-way - the other's delay - gap), and every further frame deepens the fast peer's. Slippi's sync (Phase 18) leaves the gap to the peer behind; the peer ahead only slows by 0.5%, which cannot match a peer at 92%.

**Change** (`UpdatePeerFollow`, in `UpdateTimeSync`). Every 30 frames after frame 120, the peer's frame rate is estimated as (frames this peer ran - the change of the gap) / wall time. When the gap is more than a frame over its target, is not closing (by 0.25 frames per interval), and this PC kept its own schedule on at least half the interval's frames, the peer ahead *follows*: its speed is the peer's frame rate, 2% slower per frame over the target (faster below it), changing at most 5% per interval, never below 50%. It stops when the speed is back at 1 with the gap at its target. The target is (one-way latency in frames, from GekkoNet's average ping - this peer's input delay), clamped to 0.5-2.5: the gap at which the slow PC stops rolling back. The schedule check keeps a PC that is itself behind its schedule from slowing down further (in a first version the laptop-like peer engaged once after a hitch on the host).

Logs: `gprb: following the peer's speed from frame N ...` / `... ends at frame N`; the `gprb net:` lines get `frames at the peer's speed N (the peer at X/s)`; at the end of a session one `gprb perf:` line says whether this PC could not keep full speed (more than half its frames late without a rollback before them), the peer could not (followed on more than a quarter of the frames), or neither. Harness: `PPR_GPRB_TEST_FRAME_COST_US` (every pass costs that much more CPU time: a PC that cannot keep full speed, rollbacks included; `Dolphin.Core.EmulationSpeed` below 1 is not one, since its catch-up frames find a wait to skip), `PPR_GPRB_TEST_NO_FOLLOW` (A/B), `gprb_session.py --env-b`, netsim preset `long_haul` (92 +- 9 ms).

**Results** (`gprb_session.py --preset long_haul --cpu dc --delay auto`, Null video, two Dolphins of another session running on the same PC; raw `run/qa/pacing/`). Averages over the first 2,400 frames (the macros fight; later they idle and nothing rolls back). The joiner at `PPR_GPRB_TEST_FRAME_COST_US=14500` (slow: 51-54 frames a second, every frame late, as the laptop) or `13100` (borderline: 55-58); "before" is `PPR_GPRB_TEST_NO_FOLLOW=1`:

| Run | Frames a second | Host frames ahead | Host rollback depth / cost | Host waits for the peer (polls) | Host present interval sd | Joiner rollbacks (cost) | Mismatches |
|---|---|---|---|---|---|---|---|
| slow, before (`base2`) | 53.1 | 5.82 | 6.70 / 19.2 ms | 132,627 | 8.8 ms | 0% | 0 of 5,723 |
| slow, after (`follow3`) | 52.5 | 2.07 | 3.57 / 12.5 ms | 7,485 (all before the first 10 s were over) | 9.0 ms | 1.8% (25.8 ms) | 0 of 2,909 |
| borderline, before (`border-base`) | 57.2 | 4.90 | 6.34 / 18.9 ms | 29,724 | 8.3 ms | 0.1% | 0 of 6,121 |
| borderline, after (`border-follow3`) | 55.2 | 2.18 | 3.59 / 12.8 ms | 2,745 | 6.3 ms | 1.6% (21.6 ms) | 0 of 2,751 |

The host keeps the gap at its target (2.2-2.4 frames here: 110 ms with GekkoNet's jitter of ~18 ms) instead of GekkoNet's prediction window, and its rollbacks are about half as deep. The match still runs at the slow PC's speed: that PC's frames are late either way. The earlier versions on the way: with no jitter in the target (`follow2`, `border-follow`) the gap held at 1.6-2.0 and the joiner rolled back on 2.6-2.7% of its frames at 20-27 ms each; with following ending at the first gap under the target (`border-follow`) it ended and started 5 times in a game; with a 0.8 floor (`follow1`) a joiner at 43-46 frames a second kept the host at the prediction window.

Regressions, both peers at full speed (no following expected): `long_haul` 60.0/59.9 frames a second, 0.06-0.28 ahead, 0 of 7,105; `bad_wifi` 59.9, 0.20-0.30 ahead, 0 of 6,877; `long_haul` with the joiner frozen 0.5, 0.5, 1, 0.5 and 0.5 s (NtSuspendProcess, 10 s apart; `run/qa/pacing/freeze.txt`): no following, the gap closed each time (-0.47 to +0.63 per window), 0 of 3,413. The `gprb perf:` lines read "this PC could not keep full speed" on the slow joiners, "the peer could not keep full speed" on their hosts, and the neutral line in the freeze run.

**Only a peer that says it is behind is followed** (bug report #101, 2026-10-22). SOUP#886, on a 5G home connection (T-Mobile's 192.168.12.x gateway, round trip 160-370 ms, GekkoNet jitter 70-190 ms), played 4 Unranked games against 4 opponents in the report's logs; in all 4 (`pp-admin speed`, both sides) both PCs followed each other, each keeping its own schedule (0-12% of frames late): 36-38 frames a second over a whole game against CRNG#44 (this PC at the 0.5 floor at times, 32-37 for its last 2.5 minutes), 50-54 in the others, while every opponent ran at 59.8-59.9 against everyone else that night. SOUP#886's own rows show the same following in 3 of its 4 games after the report. The gap alone cannot tell a slow peer from a jittery link, nor from this PC's own following: a followed peer runs no more than GekkoNet's prediction window ahead of this PC, so the frame rate estimated for it comes to this PC's own, and the release (the peer back at full speed) never came. Now every state message carries `"behind"` (this PC was late without a rollback before on more than half of its last time sync's frames, the test it already made of itself; `false` otherwise, reset when a match ends). A peer is followed only while some peer in the match says `true`; following also ends after FOLLOW_RELEASE (4) time syncs in a row without one (`... ends at frame N ..., keeping its own schedule`). A peer whose state has no `"behind"` (a build before this) is followed on the gap alone, as before. `gprb_status` adds `behind` and `peer_behind`. Tests: `GameplaySession.cpp` compiled alone with build/perf's flags. Not run: the harness runs above (slow joiner, borderline, both at full speed with a jittery link), since the shared build tree was left alone.

**The falling-behind notice** (the user's, 2026-10-12: players blamed the netcode or the other player; a chat line alone is not enough, some hide chat). Every 5 s after frame 120 each PC checks its own speed: more than half of the frames late without a rollback before them, and under 58 frames a second. Two checks in a row (10 s; one hitch such as a shader compiling is not enough) and it is falling behind: its state messages carry its frame rate (`"slow"`, absent otherwise; older builds ignore the field and send none), and once per match every screen shows a yellow on-screen message for 10 s under the ping line ("Your PC can't keep up. Expect slowdowns." on that PC, "<name>'s PC can't keep up. Expect slowdowns." on the others'; the user's wording) and the same text as a chat system line (`Chat::AddNotice`, local only, cleaned as any line). A peer's notice is shown no earlier than one could have been found (720 frames), so a state message left over from the previous match shows nothing. The log has `gprb: notice: ...` with the frame rate. Harness: the slow joiner run showed it on both peers 0.1 s apart (`run/qa/pacing/notice-slow`); the freeze run (a full-speed joiner frozen five times) showed none; screenshots of both windows (D3D11, PrintWindow; the harness `screenshot` command is the frame without the OSD) in `run/qa/pacing/shots/`. `ChatTest.NoticesAreLocalSystemLines` is new; not run (ENABLE_TESTS is off in the local build).

## Phase 23: "terrible connection" at 85 ms (prod, 2026-10-12)

**Symptom.** Drsmsh (host, i7-10700KF, RTX 3080, 0.1.63) against honestgamer123, 7 ranked games: "terrible connection" with the ping line in the 80s. Only the host's `dolphin.log`.

**Reading.** The network and both PCs were fine: ping 76-102 ms (jitter 1-14), 59.8 frames a second, frames ahead within ±0.3, speed ~1.000, 0-1 waits for the peer a game, 0 desyncs. The picture was not: 15-28% of presents were screen hitches (1,320-2,755 a game; the same player against GlezH at 30 ms: 3-5%). Input delay auto picked 1 (64 ms before the game, 81 in game; the cut-off for 2 is 100), so rollbacks were 1.4-1.5 deep, on 55-58% of frames, at 7.4-9.3 ms each. The presenter's hold (Phase 17) is at most 8 ms, so nearly every frame after a rollback was shown late. The rollback rate is the peer's: a rollback means the peer's input record differed from the frame before (local input is never predicted), and it differs by opponent (MarcoMLGPRO at 81-101 ms: 12% of frames; lilklon 41-42%, Huge 50-53%, honestgamer123 50-58%). The host's log cannot say whether that is play, stick or trigger noise, or something else.

The `AutoInputDelay` comment's premise ("a re-run frame is ~1.3 ms on a desktop") is out of date: a depth-1 rollback costs 5.6-5.9 ms on this player's PC and ~10 ms at depth 2.1 on this machine (`cross_country`, below).

**Not the cause: the pad record's derived fields.** GekkoNet's input is the pad thread's whole `gfPadStatus` slot (0x40 bytes) and its prediction repeats the last one, so fields that change on the frame after a press would double the rollbacks. In the slot they do not: a sync test with `+0x08..+0x17` (held, pressed, released, pressed2) zeroed on every first run (a one-off hook, not kept) changed no pass (0 of 4,629), and the per-frame log showed them 0 on every frame; only `+0x0` and `+0x4` (current buttons, equal) and the sticks and triggers carry anything. `updateGame` derives held/pressed/released itself (game pads, in the set). Nothing to drop. (Both that run and a control without the hook have a region-hash mismatch at `0x805B4E80` on every frame, sometimes `0x80B89DC0` / `0x805A0340`, with 0 checksum desyncs: dual-core sync tests on gp-v22, not looked into.)

**Not the fix: a longer hold.** `cross_country`, delay 1, D3D11 windows, dual core, full-speed 10 s windows only (raw `run/qa/padfields/`; the machine shared with six Dolphins of other sessions, run at `PPHARNESS_DOLPHIN_PRIORITY=normal`): a cap of 8 ms, 12.3% rollbacks at 10.1 ms, 17.7% hitches, average hold 5.8 ms; 16 ms, 12.2% at 9.3 ms, 16.8% hitches, hold 6.7 ms (max 14.7). The cap is not what limits the hold: the CPU's slack is (Phase 19: in deterministic dual core a hold longer than the throttle's sleep stalls the CPU thread), and a rollback that takes 9-10 ms of a 16.7 ms frame leaves no slack to hold the next frames by. Left at 8 ms. More input delay was ruled out (the user's: no compromise that changes play or adds delay for players on stable connections), as was quantising sticks.

## Phase 24: a Smash Ball that gave a Final Smash on one screen only, then a desync and a crash (prod, 2026-10-12)

**Symptom.** Unranked room, the user's Roy (host, P1) against iposbltngs's Ganondorf, Hyrule Castle, all items; round trip 34 ms, delay 1 (auto), 59.8 frames a second, 23.5% of frames rolled back (depth 1.05, max 7), one wait for the peer. The player hit a Smash Ball; on their screen it vanished and Roy did not glow; on the peer's screen Roy glowed with a Final Smash ready. A few seconds later they pressed B and the game ended with DESYNC DETECTED; then their game froze. Only the host's `dolphin.log` (kept as `run/qa/sball/prod-2026-10-12-host-dolphin.log`).

**Reading.**
- The desync check (`FrameChecksum`: game frame, the three RNGs, and per fighter instance, damage, stocks, x/y, status kind) covers neither items nor the Final Smash state. A difference there stays silent until it reaches one of those fields: here, neutral B (Flare Blade on one machine, the Final Smash on the other) changed the status kind. `gprb: desync at frame 9795`, game frame ~9915.
- The host loaded `FitGanonFinal.pac` at game frame 1822 and `FitRoyFinal.pac` at 6747, and no Final Smash file after that: the break a few seconds before the desync loaded nothing on the host. In every harness run below, each break loads the file, again after an earlier Final Smash (Roy: 4913 and 8296 in one match), and again when a rollback re-runs the break.
- The freeze: 1.6 s after the desync the game left the match and crashed in `scMelee`'s exit (sora_scene `fn_1_19968`, loaded at 0x806BB480; LR 0x806D51A8 = .text+0x19C54): a virtual call (`*(r30+0x2C)`, vtable at +0x3C, slot +0x68) through a dead object, to address 0; `Unhandled Exception 6`. So that machine's game state was not only different from the peer's but inconsistent in itself, as state left outside the set by a rollback would leave it. The process was closed before its memory could be read.

**Not reproduced** (build `9dcdd268` + the diagnostic below, `run/qa/sball/`):
- Misprediction test, Roy/Ganondorf Battlefield, Smash Ball only at the highest frequency, a recorded closed-loop match (`sb.sav`, `sb-in.json`; Roy broke balls at 4913 and 8296, Ganondorf at 5638), dual core, every first run given another frame's input: identical to the reference for 10,737 frames, twice.
- Three two-instance sessions (`gprb_session.py` with the item switch at Smash Ball only, `typical`, dual core, delay 1, 3 minutes): 10,913, 3,644 and 10,913 frames, 0 desyncs; Ganondorf broke 2 balls and Roy 5 (one of them re-run by a rollback, read twice).
- A ball broken only in a discarded run (`PPR_GPRB_FORCE_FINAL_AT`, below): `2000:0:first,2600:0` in a sync test against the ground truth `2600:0` without rollback: identical for 5,868 frames to game set. In the replay of session 2 (`s1/pass/r2`) with frames 3000-3002 or 3000-3006 run first as a chain of first runs and then rolled back (`gprb_passlog.py chain`), Roy's Final Smash at 3000 in the chain's first run only: identical to the flattened replay for 10,928 frames, and Roy's real break at 3927 loaded the file and played as in the ground truth.

**Leads not yet tested.**
- Settings that differ between players and reach the game (Phase 25 found and pinned the aspect ratio, which moves the camera; a Smash Ball under different aspect ratios was not tried): nothing pinned the Wii's aspect ratio (SYSCONF `IPL.AR`, `Dolphin.Wii.Widescreen`) between peers, and the Smash Ball's flight is bounded by the camera's range. A replay from a countdown savestate cannot test it (the game reads it at boot; `--config Dolphin.Wii.Widescreen=False` on a replay changed nothing).
- What the prod run had that the harness runs did not: the D3D11 window and real GPU, the PPOnline plugin in the Network heap, Hyrule Castle, all items (not Smash Ball only).
- A desync dump: on a desync, both machines could write their region-set state (or at least items, `ftManager`'s final fields and the camera) so that the next report shows where the states differ.

`gprb_mispredict.py`'s `--start-frame` defaults to 240; replays of session pass logs (sessions start at 120 since Phase 21) need `--start-frame 120`, or the replay drifts from frame 0.

## Phase 25: screen KOs desync between a 4:3 and a 16:9 player (prod, 2026-10-12)

**Symptom.** A Ranked set, Drsmsh (host, Zelda) against kittenbrix (Lucas), Pokémon Stadium 2 and Smashville, 0.1.67: three of seven games ended with `the game states differ from frame N` (4221; 1138 and 1139; 6095), "all kills off the top". The same host's sets against two other players that day had 0 desyncs. Only the host's logs and `.brep` files.

**Reading.** In all three replays (`FTRM`), the desync is the frame after a fighter enters the dead status (189) at the top blast zone (y = 180.01), and on that frame the host's game moves the fighter to y ≈ 193, z ≈ +130 with x shifted by 20-45 units, then down about 2 units a frame: a screen KO (DeadUp_Fall), the fighter flying at the camera. A star KO goes into the background (z negative). The KO handler (sora_melee `fn_27_171414`, the Dead status's start) rolls `randi(100)` while the camera controller (`CameraController::getInstance`, 0x80663E00, mode at +0x40 = 2 in a match) is in modes 2, 3 or 12 and picks a screen KO when the roll is at most the fighter parameter 0x5A3B (`.text+0x4E4`; P+'s "Disable Screen-KOs in teams" hooks the compare at 0x8087C310); the screen KO's start point and flight are placed from the camera.

**Cause.** The camera's framing follows the game's aspect setting: Brawl's Options > Screen (gmGlobalRecord menu data +0x28, 0x9017BE78 on P+: 0xC0 with 16:9, 0x00 with 4:3), which the game copies from the Wii's aspect ratio (SYSCONF `IPL.AR`, Dolphin's Config > Wii > Aspect Ratio) at boot, and the Wii setting itself, which the game also reads. Nothing made the two players' values equal: the gameplay session drives GekkoNet itself and never goes through Dolphin netplay, which sends the host's SYSCONF settings and save to every client. With different values the camera, effects and g3d state in the set differ from the first frames, silently (the checksum covers none of them), until a screen KO puts the camera into a fighter's position. Dolphin's own display settings (Graphics > Aspect Ratio, including custom ratios, the widescreen hack, window size, internal resolution) never touch emulated memory and play no part.

**Not affected** (harness, one peer 4:3, `run/scratch/topko-aspect/`): 14 star KOs on Final Destination and Pokémon Stadium 2 (`flows.fight` mode `upsmash` against `idle`/`random`, damage ratio 2.0), identical fighters and RNG on both peers through every KO; off-screen damage (Kirby `hover` off the side: 1% on the same frame on both); the KO handler's position clamp, which reads the camera controller's range (+0x158..+0x164: the stage's blast zones, equal under both settings). Sync tests with KOs off the top at distances 2 and 6: 0 desyncs.

**Reproduction.** `gprb_session.py --modes upsmash,idle --damage-ratio 2.0 --poke-match 0x8087C314=60000000` (the branch to "star KO" made a nop on both peers: every KO off the top is a screen KO) with the joiner at 4:3 (`--poke-b 0x9017BE78=00`, or `--config-b SYSCONF.IPL.AR=False`): desync on the first screen KO, as on prod. Both at 16:9: four screen KOs over two sessions, 0 mismatches.

**Fix.** Every player's game plays with a fresh install's 16:9; how the picture is shown stays the player's.
- The launcher starts the netplay and playback Dolphins with `-C SYSCONF.IPL.AR=True` (`WII_SETTINGS_CONFIG_ARGS`): checked with a NAND whose SYSCONF says 4:3, the game's screen setting reads 0xC0 (0x00 without the argument), and Dolphin writes 1 back into the NAND.
- The gameplay session sets the screen setting's two bits to 0xC0 at every match start and replay start (`PinScreenSetting`, before the match scene loads; the log says `gprb: screen setting 00 -> c0 (16:9) for the match` when it changes it), for a player who changed Options > Screen in game.
- Both are needed: the screen setting pinned alone, with the joiner's Wii at 4:3, still desynced at the first screen KO.

Test: `harness/tests/test_screen_ko_aspect.py` (the joiner's screen setting at 4:3, screen KOs forced): the old build desynced at its first screen KO (`desyncs_detected` 1 on both); this one runs through them with every confirmed checksum equal. A 4:3 option for a whole match (both players), as a room or Direct setting, would need the setup to carry it and our UI to fit 4:3 (the CSS's side messages are cut off there today).

**Still desynced after Options > Screen in game (2026-11-02).** MATT#695 ("desyncs ... on star ko ... not every star ko, an occasional one") switched to Standard in Brawl's Options > Screen. On prod, 30 of their 220 games (Ranked, Direct and a room, launcher 0.1.94-0.1.120) ended in a desync; most of those opponents had 1-4 desyncs in all their games. The menu (sora_menu_main) applies the choice at once through gfCameraManager's aspect setter (`fn_8001A108`, isStandard): the six cameras' aspect (+0xE4, 16/9 or 4/3 times the render mode's scale), the manager's +0x738 / +0x73C, and the render mode (`*0x805A0098`, `fn_800384CC`: +0x4C bit 0x20, +0x44 scale, +0x0A / +0x0E VI width, then VIConfigure). The manager is made once at boot (`fn_80019FEC` reads the screen setting then) and lives until the game is closed, so `PinScreenSetting` set the byte back and the camera stayed 4:3. This was also the second half Phase 25 found ("Both are needed"): a 4:3 Wii at boot makes the same 4:3 camera.

**Fix.** The plugin's match setup (`OnlineMatch::setupMatch`, every online match and replay) runs the setter with 0, as a boot on a 16:9 Wii does, on every machine. It touches the video mode only when it changes. Test: `harness/tests/test_screen_ko_camera.py`. It is a Direct game on Final Destination, damage ratio 2.0, with screen KOs forced. One game does what Options > Screen > Standard does on its main menu, and the host up smashes the idle other. With the plugin from before, that game's camera stayed 4:3 (aspect 1.333, cameras 1.269, against 1.778 / 1.732), and the first screen KO desynced on both (game frame 3747). With the fix, both cameras were 16:9, and two screen KOs (game frames 869 and 12002) ran through 12,019 confirmed frames with 0 mismatches, to game set on both. The plugin from before was run with `PPHARNESS_PLUGIN`, and both runs used the `bug183` Dolphin (`release` is older than PPOM v10). Not tested: the real Options menu (its writes were replayed here), a replay or spectated game of a 4:3 player, and Mac/Linux.

**Desynced again against a Wii on a 4:3 TV (2027-01-01).** 4 of the first 46 prod games between a Wii and a PC ended in a desync, all on a screen KO. The Wii's match setup ran the camera's setter, but nothing pinned the screen setting there (`PinScreenSetting` is Dolphin's), and the setting alone moves the fighter: with the 16:9 camera and the setting at 4:3, the recorded games played back on a PC gave the Wii's checksum, bit for bit, on the frame that desynced. `drawForTv` (`online_match.cpp`) pins the setting on a Wii. It pins the cameras' aspect too: the setter multiplies it by the width of the TV's format (0x80423488, 16 bytes a format, the 16:9 one at +0xC), 0.9744 at 60 Hz and 0.96875 at PAL's 50 Hz, which no PC has. Played back with that one, a recorded game differed on the same frame of the screen KO; no such game was seen on prod. Test: `test_wii_screen_ko.py`, a stand-in at 4:3 with either format's width.

**What a different screen shape changes (2026-12-24).** Recorded P+ v3.2.1 games were played back with a real 4:3 camera (the menu's setter run for 4:3, then made a no-op so that the match setup could not put 16:9 back; aspect 1.333 checked in the match) and compared with 16:9 every frame: RNG, and each fighter's damage, stocks, position and status.
- **A screen KO recovers.** The Dead status' per-frame pose (sora_melee `fn_27_172E90`) puts the fighter at inverse(gfCameraManager's view matrix) x an offset; the offset, its speeds and the length come from constants, and which KO plays comes from the RNG roll. Only the dead fighter's x/y differ, for at most 177 frames: 132 in status 0xBD and 45 in 0x10B (waiting). Rebirth (0xBE) sets a fixed position and everything is equal again. The session ends because the checksum holds that x/y, not because the match went another way.
- **Counts.** 60 recorded games (15 stages, 38 characters): 54 identical throughout, 6 first differ on the frame after a screen KO. 12 games with every KO off the top made a screen KO: 17 spans, nothing but the dead fighter's x/y. 19 stages with every item on high and hazards on (the same inputs, the setup rewritten) and Pokemon Stadium 2: no difference before the recording's last frame, none of them with a KO off the top. 8 vBrawl games: identical, no screen KO in them. In 187 recorded games, 25 of 322 KOs off the top were screen KOs (132 frames; a star KO is 130).
- **Not only the picture: Snake's Final Smash.** With a Final Smash forced three times in one game for each of 35 characters, 34 were identical and Snake's x/y differed for 1,272 frames, alive (statuses 0x130-0x132; a second 16:9 run was identical to the first). His sight (`wnSnakeRgb6Sight`) is placed with `gfCamera::calcProjection3Dto2D`.
- **Read, not run.** The Dragoon's sight (`itDragoonSightCustomizer`) uses the same projection. `aiMgr` marks a weapon as seen only while it is inside the camera's view, so a CPU player could act differently.
- **Not tried.** Two live games at different shapes with a checksum that leaves the dead fighter's x/y out, 3-4 players, the other builds, EmissaryRecomp. A whole-machine session compares all of memory and needs one shape whatever the checksum does.

**A screen of another shape (2026-11-13).** The cameras stay these 16:9 ones on every machine; what a machine draws is fitted to the shape it shows the picture at (a 21:9 or 4:3 window, Graphics > Aspect Ratio), in the projection a camera hands to GX and nowhere else: docs/game-code.md, Any screen shape. `harness/tests/test_screen_ko_local_aspect.py` runs this phase's screen-KO reproduction with one machine drawing for 21:9 and the other for 4:3.

## Phase 26: the frame cost profile, and cheaper saves and loads (2026-10-13)

**Report.** A player (host, i7-7700K, GTX 1070, 0.1.69): Auto input delay is "unplayable" at 100+ ms (input delay, uneven frame rate, freezes); delay 1 at 140 ms "with a little teleport" felt much better. Their `dolphin.log`: the Auto game (delay 2, 116 ms in game) rolled back on 35.8% of frames at depth 2.25, cost 14.6 ms a rollback, 75% of frames late, 17 waits for the peer and frames ahead down to -4.5 (the freezes: that link's jitter); five games at delay 1 (set, 137-143 ms) rolled back on 16-20% at depth 2.7, 16.5-17.3 ms a rollback, 40-47% late. A player's own delay only moves rollbacks onto the other screen, so the comparison was the opponent and the link, not Auto. What every high-ping game shared: a re-run frame cost about 6 ms on that PC, so a rollback of depth 2-3 took a whole frame.

**Profile.** `Core/Rollback/FrameProfile` counts where a session's frames spend their wall-clock time, re-run and presented passes apart; GameplaySession takes the differences around each pass (from the end of a loop top to the next) and logs one line every 600 presented frames and at the end:

    gprb frame cost: frames A-B: re-run frames N avg X ms: game code, waiting for the GPU thread (by SyncGPU reason), events (gpu, vi, audio, ios, devices), throttle sleep, save, loop top; GPU thread busy (presenting); loads N avg X ms; presented frames ...

- *game code*: the pass minus everything below: the JIT running Brawl.
- *waiting for the GPU thread*: the CPU thread blocked in `SyncGPU` (by reason), `FlushGpu` or `WaitForGpuThreadIdle`.
- *events*: CoreTiming callbacks by category, without the waits and throttle sleep inside them. *gpu* is mostly `SyncGPUCallback`, the deterministic GPU thread's preprocessing on the CPU thread. Timed on one pass in 7 and scaled (about 1,000 events a frame; two clock reads each cost a few percent of it).
- *save*: the snapshot after the pass and its checksum; *loads* per rollback; *loop top*: GekkoNet, the network, time sync, waits for the peer (presented passes).
- *GPU thread busy*: the GPU thread executing commands while the CPU thread ran those passes (it runs in parallel; the CPU feels it only through the waits).

`gprb_status` has the totals as `frame_cost` (docs/harness-protocol.md); `gprb_mispredict.py run --video D3D11` prints them. `PPR_GPRB_NO_FRAME_COST=1` turns the profile off.

**Findings** (`gprb_mispredict.py run`, FD Mario/Marth, a 3-frame rollback every frame, dual core, D3D11, unthrottled; this PC shared with other sessions' Dolphins). A re-run frame cost 2.3-2.8 ms: game code 1.3-1.6, save 0.62-0.72, GPU preprocessing events 0.21-0.25, waits for the GPU thread 0.11-0.15 (nearly all *aux space*), the rest small; a load 0.85-0.99 ms. GPU thread 0.9-1.2 ms a pass, in parallel. The Null backend gave the same CPU-side numbers.

- Saves and loads walked the whole dirty-granule bitmap byte by byte: about 1.4 million entries for MEM1 and MEM2, for a few thousand marks (8,600 granules a frame). Then each memset the whole range to clear it. Each save also allocated a 4 MB index list. Each load memset and then scanned 1.4 MB of "needs a source" flags to find the granules the base snapshot supplies.
- *aux space*: deterministic dual core copies display lists and indexed XF data into a 2 MB buffer for the GPU thread. When it runs out, `SyncGPU` drains the GPU thread's whole backlog: once every 4 frames, about 0.5 ms each.

**Changes.**
- `JITDirtyBitmap::ScanAndClear`: reads 8 entries at a time and clears only the words that had marks, with an atomic exchange, so a mark the GPU thread sets meanwhile (an EFB copy to RAM) is kept for the next scan instead of being lost to the memset. Saves use it (into a list kept with the slot) and so do loads.
- Loads list the granules they flag and walk only those for the base snapshot; the flags are clear between loads.
- The aux buffer is 8 MB (`AUX_FIFO_SIZE`; not part of savestates).
- A ring buffer that waits only when full was tried instead. Dolphin died a few seconds into every session with it, and no debugger was available to say where, so it was not kept.

**Results.** Same benchmark, old and new builds interleaved (3 pairs): 8.4-9.2 → 6.5-7.2 ms per game frame (-22%); save 0.64-0.67 → 0.15-0.16 ms; load 0.87-0.93 → 0.22-0.24 ms; aux-space waits 0.11-0.13 → 0.03-0.07 ms a pass. Two instances through netsim `cross_country`, delay 1, D3D11, dual core, to game set (raw `run/qa/fcost/sess-*`; the two runs at different times on the shared machine):

| build | rollback cost (depth ~2.1) | re-run frame | late frames | screen hitches |
|---|---|---|---|---|
| before | 10.1 / 10.8 ms | 4.3 / 4.6 ms | 801 / 792 | 582 / 598 |
| after | 5.9 / 6.0 ms | 2.8 / 2.9 ms | 381 / 398 | 375 / 355 |

Determinism: the new build's runs (`ref,mp,mp`) equal the old build's reference trace on all 2,245 compared frames; the session had 0 checksum mismatches on 3,177 frames and equal traces.

**What is left** (per re-run frame, this PC): game code 1.3-1.9 ms; GPU preprocessing 0.3; waits for the GPU thread for *other* (CP status reads) about 0.25 in sessions. The game code is Brawl's own frame, its rendering included (Phase 28: skipping it in re-run passes changes the effect heap, and with it the game). The player PCs' numbers will come from the `gprb frame cost` lines in their logs.

## Phase 27: start-of-match hotkeys online (players, 2026-10-14)

**Report.** P+ Samus starts a match in ice mode when the side taunt is held during her entrance ("Samus can now start a match in ice mode by holding the side taunt on entry", PM 3.6); players said it never works online.

**Cause.** Offline (P+ v3.2, Samus vs Samus on FD, P2 holding D-pad right): held from the stage pick, P2's forward smash is ice; held only from game frame 121, fire. Her entry subaction checks the hold at its frame 30, and the fighters enter at game frames 2 and 92 (a 1v1), so the game reads it before 120. Online every port read neutral input from the first barrier to `start_frame` (Phase 21: loads into the region set run to about frame 95 and cannot be rolled back), so no hold made before the countdown could ever reach the game, for any port or character.

**Change** (`GameplaySession.cpp`):
- Each machine samples its player's digital buttons (`SampleHold`: the lock-in's controller, gfPadStatus +0x0, START and 0x80 masked off) when it reaches the first barrier, i.e. when the match appears after the load, and sends them in its state message (`hold`, with `at_s`, only for the current match index).
- The host fixes every port's countdown buttons once every player still in the session has sent its hold (a player who left before: none) and sends them with its sync block (`holds`, per port). A joiner applies the sync block only once it has them and takes the host's list, so every machine runs the countdown with the same buttons whoever leaves meanwhile.
- `CountdownSlots` (was `NeutralSlots`) gives each playing port its buttons at +0x0 and +0x4 for every countdown frame; sticks and analog triggers stay neutral (a tilted stick or an analog shield in the countdown would only wobble an entrance, and a stick at rest is never exactly centred). Still no rollback before `start_frame`. Sync tests keep a neutral countdown.
- Mixed builds: the setup hash includes `COUNTDOWN_INPUT_VERSION` (1), so a build from before fails the first barrier ("match setup differs") instead of desyncing.
- Replays: `SETP` has `holds`, playback runs the countdown with them, and the spectate stream carries them with `SETP`. `Replay::SIM_VERSION` is 2; a version 1 file has no `holds` and ran a neutral countdown, which is what playback does without them, so playback takes 1 and 2 (`SimVersionPlays`); a version 2 file on an older build is refused, with "Play anyway".

**For players.** The hold must already be down when the match appears: hold the button through the load (from the stage pick, or from locking in), and let go before GO, or the taunt comes out. Buttons pressed after the match appears count only from game frame 120, as before. (Since bug report #486, 2026-12-05, the holds also stay held to game frame 140: see "P2's entrance hotkeys" below.) This covers any character's entrance hotkey; Zelda has none in P+ v3.2 (her move scripts were checked).

**Verification** (Dolphin `run/bin/starthold`, the plugin built 2026-10-14 17:27, raw logs `run/bin/starthold-test*.log`):
- `harness/tests/test_online_start_hotkeys.py`: a Direct game, Samus against Samus, ivy holding D-pad right from her search through the load. Both machines logged countdown buttons `0x0002 0x0000 0x0000 0x0000` (D-pad right is 0x2 as the game reads it: BrawlHeaders' bitfield, not its `#define`). After GO both forward smashed: ivy's ice and flint's fire on both screens (`run/artifacts/game-bridge/start-hotkeys/`), 0 mismatches on 336 confirmed frames. A fresh Dolphin played ivy's replay with no checksum mismatch and showed the same smashes (`run/artifacts/replays/start-hotkeys/`). Passed twice with the holder as host; an earlier run with the holder as joiner (P2) logged `0x0000 0x0002 0x0000 0x0000` on both (that run then failed on the test's wrong D-pad constant).
- `gprb_session.py --preset typical --cpu dc` (neutral holds, the harness's own barrier path): 6,639 frames, 0 mismatches on 6,624 confirmed frames, identical traces.
- `gprb_synctest.py --scenario ps2-peach-gw --distance 2`: to game set, 0 desyncs. Its region hash differs at `0x805A0340` / `0x805B4E80` (sometimes `0x80B89DC0`) on every frame, as on the build without this change (`run/bin/switchfix`, same scenario: same addresses, 0 desyncs) and as noted in Phase 23's sync tests. Raw: `run/qa/start-hotkeys/`.

## Phase 28: no render in re-run passes: not deterministic, not shipped (2026-10-16)

**Why it was tried.** Prod bug #27 (Drsmsh, i7-10700KF, against Smear at ~95 ms in game, auto delay 1): 0 desyncs and a steady link, but 13-28% of presents were screen hitches. About 60% of frames rolled back ~1.7 deep at 7-9 ms, past the 8 ms present hold (Phase 17). A re-run frame cost 3.7-4.2 ms there (game code 2.6-3.0), as in Phase 23. Phase 26 made saves and loads cheap, so Brawl's own frame is what is left, and 55-60% of its main-thread instructions are `renderPre` and `render` (`docs/nplayer/determinism.md`, cost section). The user's call: keep the auto delay cut-offs and try skipping `gfTaskScheduler::render` in re-run passes. **Result: skipping the render cannot be made deterministic, so nothing was committed.** The user then lowered the auto delay cut-offs from 100/150/200 to 90/140/190 ms in game (about 73/123/173 ms of ping before the game), so bug #27's ~95 ms games now get delay 2.

**The frame, read from the code** (`gfApplication::mainLoopSub` = `fn_80016F8C`, disassembled with the harness's `disasm`):
- Loop top 0x800171B4 → logic steps (`fn_80017618`, one per pass in a session) → post-logic calls → render dispatch 0x80017404 → in a match `renderNormal` (`fn_8001789C`) → `fn_80023C70` (draw sync token 0xFFE0, flush) → frame counter → loop end.
- `renderNormal`: `gfKeepFrameBuffer::update` (a requested screen capture), `GXDrawDone`, `gfTaskScheduler::renderPre`, the frame buffer's start `fn_80023AE4`, `gfCallBackList::process(app+0x114)`, then (through P+'s code at 0x805676D8) `gfTaskScheduler::render`, `gfCallBackList::process(app+0x118)`, `gfKeepFrameBuffer::render`.
- `fn_80023AE4` waits in `GXDrawDone`, finds a free XFB slot and **copies the EFB to it** (`fn_80023ECC`: `GXCopyDisp` with clear), then `GXSetDrawDone` and token 0xF000. So the copy at the start of a pass's render holds the picture the *previous* pass drew, and the VI post-retrace callback (`fn_80023CA8`) shows it. A presented pass therefore shows the picture of the pass before it. Only re-run passes followed by another re-run pass could ever skip (depth-1 rollbacks: none). With every re-run pass skipped, 12 of 12 screenshots taken during a distance-3 sync test were pure black (a cleared EFB); with the last re-run pass rendering, 12 normal pictures (`run/qa/rskip/shots-*`).
- The draw-done path is not an interrupt. `moMeleeDrawDownCallback` (`userProc` = `soDisposeInstanceManager::notifyDrawDone`) sits in `app+0x114`'s list (`mo_melee`'s `_prolog`), which `renderNormal` processes synchronously right after the frame buffer's `GXDrawDone`, before the task render. The draw-sync callback `fn_80023DD4` passes tokens below 0xF000 to a user callback, but the DOL issues only 0xF000, 0xFFE0 and 0xFFF0. (Phase 6 inferred an interrupt chain; the code says otherwise.) Skipping `gfTaskScheduler::render` alone keeps all of this.
- `gfTaskScheduler::render` walks its 14 task lists twice and calls `fn_8002DEDC(task, pass)`, a pure dispatch to the task's vtable +0x4C / +0x50. Every task's slots are the empty defaults (0x8002DECC / 0x8002DED0) **except `gfScnRoot`** (pass 1 `fn_8000E1F4` = `blr`, pass 2 `fn_8000E214`). All of a match's drawing is one call, the scene root's g3d/ef render: the shadow and copy passes `fn_8000F4F0` and `fn_8000EB1C`, then per layer the g3d calls `fn_801ACBEC`/`fn_801ACC64`/`fn_801ACD50`/`fn_801A12AC`/`fn_801ACE98`, the effect draws `fn_8005AD04`/`fn_8005B838`, EFB copies, and `gfCamera::setGX`. So there is no subset of tasks to skip.

**What was built and measured** (not committed; `run/qa/rskip/render-skip-experiment.patch`, frozen builds `run/bin/rskip-base` = HEAD and `rskip-new` / `rskip-task`): a replace hook at `gfTaskScheduler::render` (later at its two `bl fn_8002DEDC` call sites), active in re-run passes whose next pass is a re-run pass too; `PPR_GPRB_RESIM_RENDER=full|all` for A/B; `render_skips` and a per-kind `render_skipped` in the frame cost profile. Interleaved with the base build on this PC (shared with other sessions' Dolphins):

| | base | render skipped |
|---|---|---|
| `gprb_mispredict.py` FD Mario/Marth distance 7 (5 of 6 re-run passes skip): re-run pass | 1.84 / 1.81 ms (game code 1.30 / 1.28, GPU thread busy 1.30 / 1.32) | 1.31 / 1.06 ms (0.76 / 0.63, 0.52 / 0.40) |
| `gprb_session.py --preset cross_country --cpu dc --video D3D11 --delay 1` (depth ~2, render skipped in 49% of re-run frames): re-run frame, host / joiner | 3.07 / 3.10, 3.20 / 3.22 ms | 2.59 / 2.74 ms (a second run 3.82 / 3.52 with a 0.5 s stall) |
| rollback cost | 6.29 / 6.31, 6.37 / 6.67 ms | 5.26 / 5.70 ms (5.55 / 6.86) |
| screen hitches per 1,000 frames | 129 / 133, 123 / 131 | 109 / 117 (134 / 115) |

So a skipped pass cost about half a rendered one, and rollbacks of depth ~2 got ~15% cheaper. Depth-1 rollbacks gain nothing (the frame-copy order above). For bug #27's depth ~1.7, the gain would have been roughly 1 ms of the 7-9 ms (an estimate from these ratios).

**Why it is not deterministic.** Against a ground truth without rollback:
- Passed: FD Mario/Marth `ref`/`mp` at distance 3 and 7; Peach/G&W, Link/Snake, Ice Climbers/Charizard with items, Toon Link/Diddy (`mp` and `ref` at 7, `ref` at 3, dual core); two `cross_country` sessions (0 checksum mismatches, equal traces).
- The coverage sweep (`gprb_sweep.py`, single core, distance 7, each run's flattened pass log replayed as its ground truth; raw `run/qa/rskip/sweep/`): mirror 41 pass (1 harness error), stage 10/10, fs 7/7, **items 5 pass and 1 drift** (`i-peach-diddy_kong`, game frame 2970), **ffs 0 of 7: every forced Final Smash run drifted** (game frames 120-2183). Each drift replays exactly from its pass log, and the same log with `PPR_GPRB_RESIM_RENDER=full` equals the ground truth, so the skip alone causes them.
- `PPR_GPRB_RNG_LOG` at the divergence: the rendering run makes extra `g_mtRand` calls *from logic*. In `ff-mario-pikachu` (session frame 393) they come from `gfTaskScheduler::process` → sora_melee `Fighter` code at .text+0x136634. In the items run (session frame 2850) they come from code at 0x809AD6E8 with P+'s 0x8057C97C, and no Final Smash was involved (no `setFinal`, no `Fit*Final.pac` load).
- `cpu_trace` of game frame 513 (`ff-mario-pikachu`) in both runs, diffed (`gprb_resimtrace.diff`): before the first control-flow split, `gfArchiveManager::update` already loads a different allocation address (0x80BC3B00 against 0x80BD2660). The split itself is in `fn_8005C2B0` (the effect manager's list walk), on a list pointer at 0x80BFBFE4 that is 0 in the skipping run. Region-set dumps at session frame 392 (`PPR_GPRB_DUMP_FULL`, `gprb_memdiff.py diff --only-inset`): memory at 0x80BBE340+0x640 is free (0xCC fill) in the ground truth but holds live objects in the skipping run. Every one of these addresses is in the **Effect heap** (0x80B8DB60+0x9ED00).
- The cause: nw4r::ef releases dead effect objects as a side effect of drawing them. A skipped render leaves them allocated, so later effects get other addresses and the effect lists another order, and anything that walks them with the RNG (Final Smash auras, items, effect commands' `randf` as in Phase 6) diverges. The render also leaves render-side state in the set: g3d/camera matrices (`0x804A3E40`, `0x804A7F40`, `0x80662B80`), the fighters' instance heaps, and the effect system's pools. A region-hash sync test of plain FD Mario/Marth already differs from the first run at Effect-heap chunks (`0x80C0BB60`-`0x80C0DB60`) on every frame; it had 0 checksum desyncs only because nothing in that match read them. Between peers this is a real desync, not just a drift: two machines with different rollback histories hold different effect heaps.
- Not a fix: skipping only some tasks (all drawing is one task); skipping only without items or Smash Balls (the Effect heap diverges in every match, and plain matches stayed equal only because nothing read the difference).

**What a deterministic version would need**, if this is picked up again: in a skipped pass, run the parts of `fn_8000E214` that change game memory and leave out only the GX command generation. At least the effect system's draw-time releases are needed, and probably g3d's world/view matrix calculation. That means mapping nw4r g3d's `ScnRoot` and nw4r ef's draw path in Brawl's DOL (no symbols for them), then the full sweep again (items, fs, ffs). Even then, depth-1 rollbacks would gain nothing unless each frame were also shown from its own pass (a change to the presentation path).

## Phase 29: which fields a failed setup check differs in (bug report #40, 2026-10-18)

**Report.** KLON#285 (bug #40, 2026-10-17): matched with SunnyPM three times in a row, "DISCONNECTED" each time. Every session ended at game frame 1 with `match setup differs (local ed0fb04d4e42017b, peer fd8e2b68b9b97ca0)`: the barrier's setup hashes differed. KLON's key matched its working games but for SunnyPM's tag controls, which are not the cause on their own (DR#950 plays with a custom layout). SunnyPM played no game with TIRE#6 right after either, and normally after restarting the game. DR#950's logs (bugs #49/#50) have the same failure against JMAC#179, who played no Unranked game in about 20 matches that evening while their room games (on the host's SD card) worked. Only the two hashes were exchanged and each machine logged only its own key, so which field differed could not be known without the other player's logs.

**Change** (`GameplaySession.cpp`, `PeerData.cpp`):
- At the barrier the state message carries the setup key (`setup_key`, hex, about 0.9 KB) and what else the hash covers (`setup_start`, `setup_cv`). The peer keeps the last one it got (its barrier may fail after ours has moved on).
- When the hashes differ, each machine logs the fields the peer's key differs in (`PeerData::SetupKeyDiff`, which follows `SetupKey`'s layout: the init block's bytes, each player's character, state, stocks, costume and team, each pad's buttons and flags, the player → pad map, the set rule, stock control's handicaps, hazards, the item switch, the Code Menu values), e.g. `P1's setup differs from ours in: P1 costume 00, peer 17; pad 1 C-stick 0c, peer 05`, then the peer's key in full. With equal keys it logs the start frames and countdown input versions the hashes cover; a key that does not hash to the peer's hash is logged as stale, a missing one as an older build.
- A replay whose match setup differs from the file's logs the same field list.
- Nothing changes for the players: the match is refused as before.
- Tests only: `PPR_GPRB_TEST_SETUP_DIFF=<port>` changes that player's key's last byte (a Code Menu value).

**Tests (Phase 29).** `PeerData.SetupKeyDiffNamesTheFields` and `PeerData.SetupKeyDiffFollowsTheKeysLayout` (KLON's real key from the report: a costume, a C-stick, a Code Menu value, the stage, the set rule; a team battle's shifted layout, stock control's handicaps, keys of different lengths, the line limit). `harness/tests/test_online_ranked.py::test_setup_mismatch_logs_the_fields` (two instances, P2's key changed: the machines name that one Code Menu value).

## Phase 30: 12 extra random draws in Din's Fire on one machine, and a log of each desync's RNG calls (bug report #50, 2026-10-18)

**Report.** DR#950 (Drsmsh, Zelda, joiner P2) against GREG#178 (Squirtle, host P1), Unranked, delay 1, 38 ms: "Zelda's side b seemed to have desynced the game twice in a row". Game 1 (Battlefield) desynced at session frame 1250, game 2 (Pokémon Stadium) at frame 120. Both players were on v0.1.86.

**Which machine.** Drsmsh's two .brep files played back on a fresh harness Dolphin give exactly Greg's checksums at the desync frames: 77b84576 and bb73e8ee, the EVNT events' `remote`. So Drsmsh's machine left the inputs. At both frames the fighters' CRC is the same on both machines (game 2: e30119b4), and only g_mtRand differs. His seed is exactly 12 LCG steps (`s * 0x41C64E6D + 0x3039`, 31 bits) ahead of the fresh one, and the frame before agreed, so his game made 12 more draws in that one frame. Both frames are 11 frames after a side-B press with B held: Din's Fire at the flame's spawn (game 2: a jump at 101, B with the stick left at 109, the flame steered through 120). A fresh machine draws 4 numbers in each of those frames, all from the same sora_melee caller (`0x8091518C` / `0x809151B0` under `0x808F3F48`), and none in Din's Fire. P+'s `ft_zelda.rel` calls randi/randf only in `ftZeldaCutInTransactorFinal` (its Final Smash cut-in). So the 12 draws came from shared sora_melee code taking a branch that depended on state only his game had.

**Not reproduced on a fresh machine:** Din's Fire held and steered for ~45% of Zelda's actions against Squirtle on Battlefield, in `gprb_synctest.py` (distance 2, dual core, 2 runs each with sound dedupe off and on) and in `gprb_mispredict.py` (mispredicted first runs; play, dedupe and suppress sound modes, each trace identical to a straight run with no rollback). Also not reproduced by playing the replay with his `[Online] Music = False`, or on a Dolphin that had just sat in the search waiting room as Zelda while a Pokéball released Mew. His costume (25) was the same in all his clean games, P+'s replay writes did not fail, and his previous ~45 Zelda games (as host and as joiner) had no desync.

**Change** (`GameplaySession.cpp`, `HLE.cpp`): what was missing was which code drew the extra numbers on his machine, which only his own log can say. `GprbRngTraceHook` (`mtRand::generate`'s entry) is now always installed. The session keeps the newest pass's calls of the last 64 frames (at most 48 calls a frame: the generator, its seed before the call, the LR and 5 callers). At the match's first desync it logs the desync frame and the 3 frames before it (`gprb rng calls before the desync at frame N`, docs/game-code.md "DESYNC DETECTED"). The `desync` control message carries the frame (`"f"`), so the peer that hears of it logs the same frames; a replay that differs from its recording logs the block too. `PPR_GPRB_RNG_LOG` still logs every call.

**Tests.** `test_online_game.py::test_desync_logs_each_machines_rng_calls` (new: g_mtRand moved 12 draws ahead on A only. Both logs have the block for the same frame, frames 243-245 are the same calls on both, and the desync frame's callers are the same on both). Played back, Drsmsh's game 2 replay logs frames 117-120, 4 calls each, from the callers above. Raw: `run/bug-reports/bug-50/`.

## Phase 31: the local controller read a frame apart under rollbacks (bug report #70, 2026-10-20)

**Report.** XTRM#355: "against players over 100 ping my L button feels unresponsive half the time ... full hopping when I try to wavedash".

**Measured** (`harness/tests/test_diag_bug70.py`): player A's buttons carry a counter of 59.94 Hz fields, B's stick moves every frame or two so that A rolls back, and A's replay says which counter value each frame ran with. Direct through netsim at 57 ms each way (127 ms in game, auto delay 2, 60% of frames rolled back at depth 2): 12% of the frames took the same controller sample as the frame before and 12% skipped one; on a LAN 0.1%. A press then moved a frame against the one before it, a jump was held a frame longer (a full hop), and a press held for one frame could be lost.

**Causes.** A frame's local input is a pad slot made by Brawl's pad thread from the SI poll a field before the frame's loop top. The throttle sleeps at that poll (Rush Frame Presentation with present pacing, Phase 17), so the controller is read at its due time, a field after the last read. Two things broke this under rollbacks:
- A rollback runs its re-run passes and the presented pass in one real frame. Region snapshots do not rewind the ticks, so every pass makes real SI polls, and the poll the next input came from was a live read that came the re-run's length late (~4 ms at depth 2). Reverted on the way: a latch of the controller taken at each loop top (the loop tops come late after a rollback and then bunch up: 44% repeated and 43% skipped samples).
- The pad thread's pass and the main loop top come at nearly the same emulated time, in either order: a region load puts the guest's alarm times back but not the ticks. On some frames the newest pass was made from the poll just before the loop top, on others from the poll a field earlier. The capture's sample age then went 17.6, 0.9, 17.6 ms: one sample taken twice, the next skipped. The read log (below) found this once the first cause was fixed (93% one-step frames, 3% of the steps from it).

**Change.**
- `Gprb::ReadHostPad` (`CSIDevice_GCController` / `CSIDevice_GCAdapter::GetPadStatus`, network sessions only: `SetHostPadsScheduled`): every read of a local controller stands for an instant on the throttle's schedule (`CoreTimingManager::ScheduledHostTime`). In a rollback's re-run, the read returns the last read before it, which was taken at the frame's due time (if that read is older than 100 ms, after a wait for the peer, it reads now). A read behind schedule gets the state the controller had at its due time, from a timestamped history: the Wii U adapter's read thread keeps one (`GCAdapter::InputAt`, 128 payloads), and so does the harness (`Harness::PadOverrideAt`). Pads mapped in Dolphin (keyboard, XInput, SDL) are read when called and have no past, so such a read is taken now (`late live` below). No poll that makes a local input is behind schedule in a session, unless a frame runs longer than a field. A sampler thread would give mapped pads a past, but it would contend with the SI poll for ControllerInterface's device mutex. All other reads are taken now, as before.
- `CaptureLocalInputs` (network sessions) takes the newest pass whose read stands for an instant at least half a field before the loop top's due time (`PadsSampledBefore`), i.e. always the poll a field before. At an unlimited speed (no schedule) it takes the newest pass.
- The `gprb net:` line: `pad sample age` now counts from the instant the read stands for, not from the pad thread's pass (the pass comes ~1.6 ms after its read). It also gives `pad reads N on time, N in re-runs (N read anew), late N from history N live (max X ms)`.
- Harness: `pad_counter` (docs/harness-protocol.md). The port's buttons count fields of Dolphin's own clock at every read, so the test's counter has no RPC jitter. With `pad_set` from a Python thread, the RPC's ~0.5 ms jitter at the sample phase cost 2% of the steps.
- Diagnostics: `PPR_GPRB_PAD_READ_LOG=<file>` (`%p` is replaced by a number of the process's own) writes one line per controller read (`R`), pad-thread pass (`P`), loop-top iteration (`L`) and capture (`C`), with times in us.

**Results** (`test_diag_bug70.py`, ~3,500 frames each, now asserting at least 98% one-step frames): rtt130 99.68% and 99.72% (0 repeated, 10-11 skipped: the counter runs at 59.94 Hz and time sync ran the game up to 0.08% slower), LAN 99.91% and 99.83%. Before: rtt130 74%, LAN 99.9%. At rtt130 the capture took a pass other than the newest on 19-24% of the frames; on a LAN on 0.5%.

**Latency.** On a LAN nothing changes: the sample is 15.9 ms old at the loop top counted from the pad pass (15.8 before), 17.5 ms counted from the read. Under rollbacks the frames after a rollback used to get a fresher, irregular sample (avg 12.3-13.8 ms from the pass at rtt130). Now every frame's sample is as old as on a frame without a rollback (17.6 ms from the read; the pass that carries it runs ~4 ms after the read on a rolled-back frame, so 13.3-13.8 ms from the pass, as before), so the average age of the read at 60% rollbacks rises by ~3-4 ms. That is the price of a regular sample; a fresher regular one would need the pad pass itself moved.

**Tests.** gtests `TimedHistory.*` (2) and `HostPadReadTest.*` (3: on time, behind schedule from the history, latched in a re-run, a re-run after a long wait, outside a session); `test_diag_bug70.py` lan and rtt130 pass. Regression results are in the commit message. Not tested: a real Wii U adapter or a mapped controller (the harness drives the mapped path through `pad_counter`), 3-4 players, macOS / Linux.

## Delay profiles: Aggressive, Normal, Smooth, agreed by every player (bug report #107, 2026-10-22)

**Report.** CAPN#999, a Ranked set against a "laggy Falco" (HILD#75, 180-276 ms in game), asked whether Auto did something in the background. It did not: Auto picked 4 frames for game 1 (257 ms in game at its start) and 3 for game 2 (173 ms) and kept them. The stutter was the link: 30-50 s stretches at 250-276 ms with 15-17 ms of jitter made rollbacks 5-7 frames deep, about 17 ms each on that PC's 3.9 ms re-run frame, and the game ran at 52-53 frames a second.

**What the logs say** (every prod bug report's logs, 109 reports: 1,126 online games over 30 s, 44 players; parsed in `run/delay-study`, not committed):
- In-game ping per game: 54% under 90 ms, 39% at 90-140, 5% at 140-190, 1% above.
- A screen's rollback depth on a steady link is about ping in game / 33.4 ms - 0.5 - the other player's delay (half the round trip in frames). #107: 184 ms with the other's delay 4 gave depth 1.00, with 3 gave 2.0-2.1; 251 ms with 3 gave 3.97. The 14 games with both players' logs read about 0.4 deeper.
- Frames shown late depend on the screen's PC (re-run frame median 3.3 ms; 25 PCs under 3.5 ms, 8 at 3.5-4.5, 11 above). At the delays Auto picked, a fast PC showed 0.8-1.0% of its frames late below 140 ms and 7% at 140-190; a middle one 1.3-3.2% below 115 ms, 11% at 115-140, 19% at 140-190; a slow one 13-28% at any ping. Late frames start at about 2 frames of depth on a fast PC, 1.3 on the others; the frame rate held.
- A fixed delay was set in 9% of games, by 6 players: one always 1 (below Auto in 22 of 35 games, 3 of them at ~200 ms), five more than Auto (+1 or +2 in 80 of 99 games), although a player's own delay only smooths the other player's screen.

**The user's calls.** Keep Normal as Auto was. Add Aggressive (less delay, deeper rollbacks) and Smooth (more delay), but one player's choice is not pushed on another: a higher delay forced on a player who likes 1 frame is "brutal", and an aggressive player pushes rollbacks onto the other screen. So every player plays the same profile: the one all of them asked for, else Normal (two players: the middle of their two choices and Normal). Log every game's delay and what it cost.

**Change.**
- `ProfileInputDelay(level, ping in game)` (GameplaySession.h, static_asserts for the table). Aggressive is the least delay that leaves rollbacks at most 3 frames deep on a steady link (`DelayForDepth`: 1 up to 150 ms, 2 up to 183, 3 up to 217, 4 up to 250, a frame more every 33 ms). Normal is `AutoInputDelay` and never less than Aggressive (above ~250 ms it follows it instead of stopping at 4). Smooth is Normal + 1, but no more than the delay that leaves no rollbacks on a steady link (so Normal's 1 below ~50 ms).
- Every state message carries `dl` (the profile asked: -1, 0, 1), `dfx` (it plays a number of frames) and `drtt` (its round trip to its furthest peer). `AgreedLevel`: every player still in the session asked for the same profile, else Normal; a player on a number of frames, or on a build that sends no `dl`, counts as Normal. The delay is picked from the longest round trip any player measured (`DelayRoundTrip`), so the machines pick the same delay.
- Mid-game, the player's setting (input-delay.json) or a peer's profile changing picks it again from the round trip of the game's start (`ApplyLiveDelay`), on every machine alike.
- (Until 2026-10-23, when every mode took a number of frames, `fixed_delay_allowed` gone.) A number of frames applies only in Direct and rooms (`fixed_delay_allowed`: match modes 2 and 3, a room); Ranked and Unranked play Normal for it, live changes included.
- Other Games rooms (`MachineSession`): the player's own profile applies to their own inputs, as a number of frames does there (no agreement). `Options::delay` below 0 is a profile (`AUTO_DELAY` Normal, `AUTO_DELAY_AGGRESSIVE`, `AUTO_DELAY_SMOOTH`).
- The speed report: the replay's `ENDG` `perf` (so `spectate-end`, and `speed_reports` with migration 0022) adds `delay`, `delayProfile`, `delayAsked`, `delayFixed`, `rttStart`, `ping`, `jitter`, `rollbacks`, `depth`, `rollbackMs`, `lateAfterRollback`, `hitches`, `waits`, `waitMs`, `resimMs`. `pp-admin speed show` prints them under each game.
- Launcher: Input Delay offers Aggressive, Normal, Smooth and 1-4 frames, described as "More input delay = less rollbacks. Increase this if your games are stuttering / teleporting around.", with the agreement and Direct/rooms rules. A stored 0 (Auto) is Normal.

**2026-10-22, later: each player plays their own profile.** The agreement was for a GekkoNet bug: a player's own delay smoothed the other screen, so an Aggressive player pushed rollbacks onto it. Once fixed (5be14305, "A player's own delay smooths their own screen" below), a profile costs only the player who picks it, so the user dropped the agreement: `AgreedLevel`, `DelayRoundTrip` and the state's `dl`, `dfx` and `drtt` are gone, every machine picks its own delay from its own profile and its own round trip to its furthest peer, and a change mid-game is only the player's own setting. The speed report's `delayAsked` is now always `delayProfile` (kept so `speed_reports` needs no migration). A number of frames still applied in Direct and rooms only (until 2026-10-23: since then in every mode).

**Tests.** The static_asserts; `common::speed` unit tests (the delay fields read, a broken one left out); the `admin` speed test against Postgres (`speed show` prints them); launcher vitest (`input_delay`, `input_delay_handoff`, config), tsc, eslint; GameplaySession.cpp, GameplayOnlineBackend.cpp, MachineSession.cpp, ReplayRecorder.cpp, Rooms.cpp and ModsRoom.cpp compiled alone with build/perf's flags into scratch objects. Not tested: no Dolphin built or run (the shared build tree was left alone), so no match with the profiles, the agreement or a mid-game change.

## A player's own delay smooths their own screen (GitHub issue #2, 2026-10-22)

**Report.** GitHub issue #2 on brawlonline.net: raising your own input delay smoothed the other player's screen and left yours as it was, and lowering it pushed rollbacks onto theirs. Measured there with `gprb_session.py` on a 140 ms link, B at 2 frames: A at 8 frames left A rolling back as before and B not at all.

**Cause.** The vendored GekkoNet's frame advantage (`GameSession::HandleReceivedInputs`, the one sent with an ack, and `SendLocalInputs`, the local one) was `current frame - last received - own delay`; upstream GekkoNet has `+ own delay` at both, since the original import. `AdvantageHistory::GetAverageAdvantage` halves local minus remote, so each side's own delay cancelled: frames ahead was the frame gap alone, time sync held both on the same frame, and a screen rolled back about one-way latency minus the *other* player's delay (the "the delays cancel in the halved difference" of Phase 22 and "a player's own delay only moves rollbacks onto the other screen" of Phase 26 and the delay profiles' study describe this bug, not a design).

**Change.** `+ delay` at both. Frames ahead is now the frame gap plus own delay minus the other's, time sync drives that to 0, so a player with more delay runs that many frames behind, and each screen rolls back about one-way latency minus its own delay. With the same delay on both sides nothing changes. At this commit Ranked and Unranked played one agreed delay (above), so only Direct and rooms with fixed frames that differ, and Other Games rooms (each player's own profile), saw it; the agreement was dropped after it ("Delay profiles", 2026-10-22, later). A player on this build against one on an older build: both still agree on the gap (no oscillation), but the newer one runs its own delay behind, so it rolls back about latency minus both delays and the older one about the whole latency, until both update.

**Tests.** GekkoLib compiled alone (Common/Logging stubbed) into a scratch exe running two sessions in one process over a 70 ms one-way link in real time, inputs changing on a quarter of frames, speed nudged from frames ahead as `MachineSession::UpdateTimeSync`, 3,000 frames, B at 2 frames:

| Build | A delay | A rollbacks / 1000 f (depth) | B rollbacks / 1000 f (depth) |
|---|---|---|---|
| before | 1 | 245 (3.00) | 245 (4.00) |
| before | 8 | 245 (3.00) | 0 |
| after | 1 | 245 (3.97) | 245 (3.01) |
| after | 8 | 7 (1.86) | 232 (2.96) |

0 desyncs in all four. `harness/tests/test_asymmetric_delay.py` (from the issue: two Dolphin matches, A at 1 then 8 frames, B at 2) and `gprb_session.py --delay-a/--delay-b` were added but not run here (the shared build tree was left alone); the issue reports it fails before and passes after, with 0 checksum mismatches.

## Phase 32: a slow PC's controller came from 100 ms ago (2026-10-22)

**Found** in the input-latency research (branch `claude/early-input`, `docs/input-latency.md`). A PC that cannot keep full speed runs up to MaxFallback (100 ms and more) behind its throttle's schedule on every frame. Since Phase 31 every read behind schedule takes the controller's state at its due instant from a timestamped history (the Wii U adapter's, the harness's), so every one of that PC's reads came from ~100 ms ago: `gprb_session.py --preset long_haul --delay 2 --env-b PPR_GPRB_TEST_FRAME_COST_US=14500` (the joiner at ~52 frames a second, every frame late) logged `late 2400 from history (max 125 ms)`, and on the prototype branch, whose trace times a sample by when its state was the controller's, the joiner's input was 156 ms old when the game used it. Pads mapped in Dolphin have no history and were read live, so only adapter players (and the harness) had it.

**Change** (`Gprb::ReadHostPad`): a read more than a field behind schedule (`HostPadFarLate`, `PPR_GPRB_PAD_FAR_LATE_MS`, 0 = never) takes the controller as it is now and still stands for its due instant, so the sample choice (`PadsSampledBefore`) is unchanged. A rollback's re-run latches it by when its state was read (`HostPadRead::data_at`), not by the instant it stands for, else every re-run after one would read anew. The few ms a frame comes late after a rollback stay within the field, so Phase 31's regular samples are unchanged on PCs that keep up. `pad reads ... N far behind read now`.

**Results.** Slow joiner, on and off: `2400 far behind read now` against `2400 from history`, 0 checksum mismatches in both; on the prototype branch the same change took the joiner's input from 156 to 51.5 ms old at use (34 ms with early local input). `test_diag_bug70.py` lan 99.78% one-step frames, rtt130 99.61% (Phase 31: 99.83-99.91 / 99.68-99.72), 0 far reads in either. gtests `HostPadReadTest.*` (4, new: ReadsFarBehindScheduleTakeTheControllerNow; ReadsStandForTheirScheduledInstant's 10 ms late read now waits by spinning: two `sleep_for`s on Windows can take a scheduler quantum each and came over a field late) and `TimedHistory.*`, 5 repeats each. Not tested: a real adapter on a slow PC.

## Phase 33: host decode, the local input a field fresher (GitHub issue #1, 2026-10-23)

**Waste.** Since Phase 31 a frame's local input is the pad-thread pass made from the SI read a field before the loop top: the read just before the loop top is processed by the pad thread only after it, so the sample was ~17.5 ms old at the loop top and delay N cost N+1 frames over offline Brawl. Issue #1 (DHNishi) proposed making that newest read into the pad the pad thread would make of it, on the host, at the loop top (`HostDecodePadSlot`): the same submission point and delay, a field fresher. (The prototype branch `claude/early-input` got the same frame by handing the pass to GekkoNet as soon as it existed, for an explicit frame; the decode needs no GekkoNet change, loses no lead and keeps the send before a rollback's re-runs, so it replaces that for GameCube controllers.)

**Change.**
- `Gprb::HostDecodePadSlot`: buttons at +0 and +4 (the standard ones, `& 0x1F7F`: not the SI's origin bits), sticks at +0x30 and triggers at +0x34 through the SDK's origin (PADRead's `ClampS8` / `ClampU8`), the error at +0x38, all else 0, as `updateLowGC` and P+'s post-processing make it.
- The origin is the one each controller **reported to the game** (`HostPadOriginReported`, from the SI device's `CMD_ORIGIN` / `CMD_RECALIBRATE`): a Dolphin-mapped pad's is centred, a Wii U adapter's controller reports its rest position. Without it an off-centre adapter stick would read a few units off at rest.
- Every scheduled read (`ReadHostPad`) is decoded and kept (a re-run's latched read once); `CaptureLocalInputs` takes the newest one for a GameCube controller when it is newer than the pass Phase 31's rule picks and at most a field and a half old by the schedule. Wii Remotes and Classic Controllers stay on the pass.
- **Self-check:** every pad-thread pass of a decoded read is compared with the decode byte for byte. While the game's own pad says no controller (its error byte: none plugged, or one just plugged in that the SDK is still probing) the decode is not used and not counted. A pass that differs suspends the decode for that channel until 120 passes match again; after 10 in a session it is off for the session. A wrong decode never desyncs (both machines play the bytes sent); it would only change how the local player's input reads, so it must not stay. `PPR_GPRB_HOST_DECODE=0` never decodes.
- `pad reads ... host decode used N, declined N, checked N, differed N` in the `gprb net:` line; `gprb: pad N origin reported to the game: ...` when one changes.
- Tests: `PPR_GPRB_TEST_ORIGIN=x,y,cx,cy,l,r` makes a standard controller, once the session runs, unplugged for 20 reads and plugged back in resting there (as an adapter's controller re-plugged: the game probes it again and takes that origin mid-match; the menus before keep a centred one, else the harness's centred stick moves their cursor).

**Results** (`gprb_session.py`, dual core, Null video, on top of Phase 32):

| run | pad sample age at the loop top | decode checked / differed | checksums |
|---|---:|---|---|
| lan, decode off | 17.5 ms | - | 0 mismatches |
| lan | 0.8 ms | 13,196 / 0 | 0 |
| bad_wifi x2 | 0.9-1.1 ms | 23,992 / 0 each | 0 |
| typical, 3 players | 1.1 ms | 19,794 / 0 each player | 0 |
| long_haul, CPU-limited joiner | (far reads, Phase 32) | 9,582 / 0 | 0 |
| lan, origin 134,123 / 131,125 / L15 R12 | 0.7 ms | 13,246 / 0 | 0 |
| lan, origin 150,106 / 140,116 / L40 R35 | 0.9 ms | 10,108 / 0 | 0 |

So a frame's local input is ~1 ms old at the loop top instead of ~17.5: read -> game use at delay 2 about 34 ms instead of 51 (issue #1 measured 51.40 -> 35.15 ms). bad_wifi rollbacks are unchanged (first 1,800 frames 4.9-6.2% on, 4.9-7.1% off, two runs each): the input goes out when it did. `test_diag_bug70.py` lan 99.78% one-step frames, rtt130 (65% of frames rolled back) 99.54%, 0 decodes differed in either. The first origin runs (before the not-ready rule) turned the decode off after three passes of the SDK's re-probe (`+38: ff/00`, the game's pad not ready while the SI read was): a controller plugged in mid-match no longer does. gtests `HostDecodePadSlot.*` (3: a centred controller, an off-centre origin clamped as the SDK does, no controller) and `HostPadReadTest.TheNewestScheduledReadIsDecoded`.

**Not tested:** a real Wii U adapter (its origin goes the same way, from `CMD_ORIGIN`), single core, macOS / Linux builds.

## Phase 34: a Wii controller's input a field sooner too (2026-10-23)

**Waste.** Phase 33's decode is for GameCube controllers: a Wii Remote's, Nunchuk's or Classic Controller's pad is the game's own processing of the Bluetooth reports (KPAD, with its smoothing), which the host cannot redo. So a Wii player's frame input was still the pad-thread pass made just after one loop top and taken only at the next, a field later: read -> game use ~49 ms at delay 2, against ~33 for a GameCube controller.

**Change.** `Gprb::Session::OnPadPass` (from `PadsOnPadThreadUpdated`, after its lock) hands that pass to GekkoNet as soon as it exists, for the frame the next loop top would give it (`gekko_add_local_input_at`), and sends it at once (`gekko_send_local_inputs`); GekkoNet's local delay is one less (`GekkoDelayFor`), so the loop top's own add stays the fallback and checks the bytes (`mismatch`); the loop top's batch is held until that send (`EiReleaseBatch`: one datagram a frame); never from a re-run's pass. Only when the local controller is a Wii one (pads 4-7). GekkoNet: `gekko_add_local_input_at`, `gekko_send_local_inputs`, `gekko_local_input_frame`, `gekko_current_frame`, and an advantage bias of one frame (`gekko_set_advantage_delay_bias`, added at both advantage sites, main's `+ delay` convention since 5be14305). `PPR_GPRB_EARLY_INPUT=0`: never. `gprb input: early on (N), fallback N, mismatch N, ...; read->use median ...` every 600 frames.

**Results.** The same input goes out a frame sooner and is used a frame sooner, so the network's slack is unchanged: loopback, delay 1, read -> use 32.0-32.5 -> 15.3-15.7 ms; through netsim (60 ms each way, 8 ms jitter, 2% loss each way, both at delay 2; `test_diag_wii_bad_link.py`, a Wii Remote player and a Nunchuk player pressing at random for a minute) 49.2 -> 32.5 ms, rollbacks the same (12-23% of frames either way), re-run frames 3.5-10% more in two runs (run-to-run spread), 0 checksum mismatches in 3 runs on, 2 off (~3,500 frames each). `test_online_wii_remote.py` (Classic Controller; Wii Remote + Nunchuk) passes on and off, the Nunchuk test 19 of 20 on after the harness fix 47406400 (its earlier failures were the harness: `wiimote_input` reassigning the override the CPU thread calls, and the pad check reading inside the pad thread's pass). Not tested: real Wii Remotes, 3-4 players with Wii controllers, macOS / Linux.

## A wait for inputs names the silent player (bug report #126, 2026-10-23)

**Report.** IMPY#5, a 3-player room game with sarahkitty (host) and Puunk_, no description, sent 27 s after the game ended. Near its end every game froze for about 5.5 s: IMPY's `Stall over: 5475 ms`, the host's 5605 ms, and the session totals `waits for the peer 3 (5459 ms, max 2000.1 ms)` (IMPY), 3 (5571 ms) (host), and 4 (5475 ms) in Puunk_'s speed report. So none of the three games had hung. All three were in the loop top's wait (`HostWait`, at most 2 s a pass) for inputs that had not come, 0 desyncs, and the game finished. That is what a link outage of one player looks like, whoever it is: the other two wait for that player's inputs and that player waits for theirs. The likeliest one is Puunk_: prod mm logged their connection closed in the middle of that game at 00:44:55 and back 2.5 s later (the others' stayed up), 40 s before the freeze. But nothing in the logs said whose packets had stopped.

**Change.** `PeerView::last_packet` is the time of a peer's last datagram of any kind (control, ping, GekkoNet's, stamped by the net thread). A wait of 500 ms or more (`LOGGED_PEER_WAIT_MS`) logs `gprb: waited N ms at frame F for the other players' inputs; nothing came for up to: P1 name N ms, P3 name N ms`. A player whose link dropped sees everyone silent for the whole wait, and the others see only that player. A peer whose game stopped but whose link did not still sends its state messages (at least every 500 ms), so it shows up to about that.

**Test.** `test_online_game.py::test_a_wait_for_inputs_names_the_silent_player`: a direct match through netsim, a's packets to b dropped for 3 s. b logs waits of 2000 and 949 ms with a silent for up to 2151 and 3100 ms; a logs waits of 2000 and 817 ms with b silent for at most 200 ms; the match plays on (DolphinNoGUI built in a separate build dir). Not tested: 3-4 players, a real outage.

**More in the line (bug reports #233-#237, 2026-11-05).** SKI#549's waits said the peer was silent for at most ~50 ms (its state messages), which looks the same whether that player's packets or the peer's got lost, or the peer's game stopped. The line now goes on with GekkoNet's frame and this machine's newest local input at the start and end of the wait, and per peer: the newest frame of its input received and how far it has acked ours (start, end; `GekkoNetworkStats::received_frame` / `acked_frame`, new), the datagrams that came from it in the wait (GekkoNet's `G`/`B`, others: `PeerView::rx_gekko` / `rx_other`), those sent to it (`s_tx`) and any the socket did not take (with its `sf::Socket::Status`), and the packets GekkoNet dropped as malformed (`dropped_packets`, the session's). A machine whose packets do not get out sees the peer's GekkoNet datagrams come (its resends, every 40 ms) while its inputs stay put, and its own acks not move; the peer sees nothing from it. Checked through netsim with burst losses of about 40 packets (scratch `test_scratch_bug233.py`, build/b233): b `waited 2000 ms ... from it 0 GekkoNet datagrams and 0 others, to it 55 and 5`, a the same wait as `from it 54 GekkoNet datagrams ... its inputs to frame 909 at the start, 910 at the end, ours acked to 899 then 919`.

## A light L or R press on another action than Shield was lost to the host decode (bug report #143, 2026-10-25)

**Report.** XTRM#355, launcher 0.1.107, Windows, a GameCube controller (they wonder whether it is their PhOB): "certain connections where it seems like my L button only works half the time or delayed when every other input seems fine". Their four logs have 255 decode mismatches, 100 of them `+03:40/00 +07:40/00`: the game's pass had L (0x40) and the host decode (Phase 33) did not, with the analog values the same; most of their sessions turned the decode off after 10.

**Cause.** P+'s "Gamecube Controller Light LR Button Presses when not Set to Shield" (`ProjectM/ButtonPresses.asm`, hooks at 0x80029700 and 0x80029708, the trigger stores in `updateLowGC`): a trigger at 45 or more after the origin also presses its button (L 0x40, R 0x20, at +0 and +4) when that trigger's action in the controller's layout is not Shield. The layout byte it reads (`-0x26B0(r6)` from the pad thread's fixed stack) is `g_PadConfig + pad * 0xC` (+0 L, +1 R; 3 Shield, the default), which the match sets from each player's name tag. `HostDecodePadSlot` did not do this, so a player whose tag puts L (or R) on another action lost every light press of it while the decode was in use: the decode's frame went out without L, the pass's check suspended the channel, and the press reached the game a frame later or, if short, not at all. After 120 clean passes the decode came back and ate the next one, up to 10 times a session. Players on Shield (the default) never saw it: the hook does nothing for them. "Certain connections": the decode is used in every P+ online game, so it was only the first ~10 presses of each game.

**Change.** `HostDecodePadSlot` takes the buttons the triggers press lightly (`light`) and sets them at +3 and +7 at 45 or more (`HOST_DECODE_LIGHT_PRESS`); `HostDecodeLightPresses` gives L / R when the channel's layout byte is not Shield and P+'s hook is in place (a branch at 0x80029700 / 0x80029708 in place of Brawl's `stb`), so Brawl without P+ decodes as before. `Addr::PAD_CONFIG`, `Addr::PAD_ACTION_SHIELD`.

**Test.** gtest `HostDecodePadSlot.ALightTriggerPressesItsButtonOffShieldAsPPlusDoes`. A two-instance `gprb_session.py` (lan, dual core, 3,600 frames) with both pads' L action set to 2 once the match runs (`--poke-match 0x805B7480=02 --poke-match 0x805B748C=02`) and half the random macros an analog-only L (60-200, no digital L; a scratch wrapper over `gentle_macro`): the build before logs the report's `+03:40/00 +07:40/00` 10 times on each machine and turns the decode off (used 53 / 18 of 7,200), the fix 0 of 14,396 checks differed, the decode used for 7,199 frames on each; 0 checksum mismatches in both. Not tested: a real controller, Wii Remote / Classic Controller players (they never use the decode; P+'s Classic Controller version at 57 needs nothing here), macOS / Linux. The stick mismatches in the report's logs (mostly one-unit differences, likely the pass taking another read than the decode it is paired with; not looked into) are left as they are: the check suspends the decode for them, which costs a field of freshness, never an input. (They were that, and turned the decode off for the rest of a game: bug report #173 below.)

## The host decode's check paired a pass with a poll newer than its own (bug report #173, 2026-10-27)

**Report.** AZPM#187, launcher 0.1.108, Windows 10, Ryzen 9 3900X, a GameCube controller on the Wii U adapter, 15 Direct games against one player at 100-117 ms (delay 2 auto against their fixed 1): "Performance on Delfino's and Green Hill Zone felt worse than other stages ... PS2 felt good the whole time."

**Not the stages.** Both machines ran every game the same: this one 59.8-59.9 frames a second, 17-32% of frames late, re-run frames 4.0-5.4 ms, rollback cost 7.3-10.5 ms; the two Delfino games 25% and 17% late, Green Hill 19%, the two PS2 games 18% and 20%. The opponent's speed reports (`pp-admin speed show RAUL#523`): 59.82-59.89 fps and 0% late own in all 15. Ping 100-117 ms, jitter under 12 ms, the whole session.

**What did change from game to game:** the local input's age at the loop top (`pad sample age`). It was 1.5-2.5 ms in 9 games, but in 6 (G1 Dream Land, G4 Wario Land, G7 FD, G9 Delfino, G11 Frigate, G15 Temple of Time) it stepped mid-game to 13.5 ms (18.7 ms in G9) and stayed there until the game ended. Each step is `gprb: host decode off for this session (10 mismatches)`: 10 mismatches in one burst of 10-20 frames, after which every frame's input was the pass of a field earlier (Phase 31), about a frame more input lag for the rest of the game. G13 (Delfino) had a burst of 7, so the decode was suspended for a few seconds and then came back. G14 (Green Hill) had none, so the Green Hill game is not explained by this.

**Cause.** In every burst the pass equals the decode of the SI poll *before* the one it was checked against: the SI polls twice a field, and G1's C-stick reads game/decode `00/fa`, `fa/e4`, `e4/d3`, `d4/d9`, `e9/ff` (the d4 and e9 are the in-between polls). The check (and the pass's `sampled_at`, which `PadsSampledBefore` and the decode's "newer than the pass" test go by) took the newest read at the end of the pass (`GprbPadThreadLoopHook`, 0x8002BA84). But the pass reads the SI in `updateLowGC` and then goes on through updateLow's Wii controllers and P+'s post-processing, where the next poll (its interrupt) or another thread can come in. The pad alarm's phase against the VI-timed polls moves with rollbacks (region loads put the alarm times back, not the ticks), so for a few frames at a time a poll falls in that span. The decode itself was right; only the pairing was wrong. Any frame whose input moved between the two polls (the stick in motion) then counted as a mismatch, and one such stretch was enough to turn the decode off.

**Change.** `Gprb::PadsOnPadRead`, from `BrawlbackCapturePadThreadReadHook` (0x80029468, `updateLowGC`'s return), takes the read instants then. The pass's `sampled_at` and the check use those (`TakePassReadInstants`), not the newest read at the pass's end. `passes of an older read N` in the `gprb net:` line counts the passes a poll came into.

**Tests.** gtest `HostPadReadTest.APassIsCheckedAgainstTheReadItsUpdateLowGCTook` (a poll between `PadsOnPadRead` and the pass: checked 1, differed 0, `pass_older` 1, `sampled_at` the older read, the decode still in use; no poll: the newest; a pass that is not its read's decode still differs). Passes with the other 9 `HostPadReadTest.*` / `HostDecodePadSlot.*` tests, 3 runs (build/bug173). Two-instance `gprb_session.py` on that build: long_haul, dual core, Battlefield, 4,305 frames, 8,608 checks each, 0 differed, decode used the whole game, pad sample age 1.3-1.4 ms, 0 checksum mismatches; awful, Green Hill Zone, 1,482 frames, 0 differed, 0 mismatches. Neither run had a poll inside a pass (`passes of an older read 0`), so the harness did not reproduce the report's bursts: the slip is shown by the report's logs and the gtest, not by a run. Not tested: a real controller, macOS / Linux, and a poll between PADRead and `updateLowGC`'s return (that span is still paired as before; it is a few instructions against the whole rest of the pass).

## A poll inside PADRead turned the host decode off (bug report #986, 2026-12-23)

**Report.** HSKY#833, launcher 0.2.64, Windows 11, a GameCube controller on the Wii U adapter: about once in a long session the input delay grows by one or two frames in the middle of a match and is back to normal in the next one.

**In the logs.** The input delay was 2 the whole time, with ~0 rollbacks and no late frames. In 2 of the last 16 games `pad sample age` stepped from ~1.3 ms to 32 ms and stayed there until the game ended, right after `gprb: host decode off for this session (10 mismatches)`: ten in a row while the stick moved, each one's game value the decode of the line before. That is #173's slip, in the span its fix left out (a poll between PADRead and `updateLowGC`'s return). Across the player logs in run/bug-reports from builds with #173's fix: 73 decodes turned off in 14,478 games.

**Cause.** The game takes a port's state at one instruction, PADRead's load of the SI input register (`lwz r6,0x6404(r7)` at `0x801E6CC8`). The pass was paired with the newest poll at `updateLowGC`'s return (`0x80029468`), after the SDK's other three ports and `updateLowGC`'s own work. A poll in between was taken for the pass's. The pad alarm and the polls run at about the same rate, so once they meet there they do for many frames.

**Change.** The SI's input register read (`SI_CHANNEL_n_IN_HI`, SI.cpp) tells `Gprb::HostPadTaken(chan)`, which keeps the channel's newest read as the one the game took; `PadsOnPadRead` pairs the pass with that. A port the game took nothing from for 100 ms (no controller), and an engine that never calls it (EmissaryRecomp replaces PADRead), have the newest read as before.

**Tests.** gtest `HostPadReadTest.APollInsideUpdateLowGCIsNotThePass` (20 passes with a poll inside and the stick moving: 0 differed, the decode still in use; with the old pairing 10 differed and it is off). Two-instance `gprb_session.py` (lan, dual core, ~4,850 frames) on a build with a temporary knob that polled again right after PADRead's register read for 300 of every 600 passes, the stick moving at every poll: with the old pairing the decode went off after 10 mismatches and the pad sample age from 1 to 23.6 ms for the rest of the match, on both machines; with the fix 0 differed, `passes of an older read 300` a window, 1.0 ms throughout; 0 checksum mismatches in both. Not tested: a real controller, macOS / Linux, EmissaryRecomp.

## A START held in Ranked turned the host decode off (bug report #182, 2026-10-28)

**Found in** LOOG#701's logs (launcher 0.1.112, Windows 11, a Ranked set; the report itself is about ping and the opponent's slow PC). It was found while answering Sarah's board card that asked to move the throttle to the loop top and read the GameCube pad there. That card's premise did not hold: the local input is already ~1.4 ms old at the loop top (the median of 12,902 ten-second windows with the decode in use, across every player log in run/bug-reports; p90 2.6 ms), and a mapped pad already gets a fresh `UpdateInput` at the SI poll right after the throttle (`SI.cpp` `UpdateDevices`). The real loss was a decode that turns off: the rest of the game then runs on the pass of a field earlier, about a frame more lag. The #173 fix shipped in 0.1.112, and in its logs the decode still went off once: 4 frames, then 6 frames 1.5 s later, of `+02:00/10 +06:00/10` and `+02:01/11 +06:01/11` (the game's pad without START, the decode with it, A held in the second burst), then "host decode off for this session (10 mismatches)". The other post-fix mismatches in the reports are scattered one-poll stick slips (bug #178: 18 in 370,000 checks), which only suspend the decode for a moment.

**Cause.** P+'s "Pause Set to Off -> Hold Start to Pause v3" (NETPLAY.txt, a hook at `0x801E6D24` on the pad read's `stw r0,0(r30)`) works like this: while its pause-off word `0x80584084` is 2 (a match whose pause is off) and the game is not paused, it takes a held START out of the read until the channel's hold timer (`0x80584080 + 8 * chan`) reaches 50. In Ranked the plugin sets the timers back to 0 every frame (`noPause`), so START never comes through. The decode kept START. Every pass with START held then differed from its decode, and a START held for 10 frames in Ranked (or Teams) turned the decode off for the rest of that game. Reproduced with `test_online_ranked.py::test_ranked_has_no_pause_and_closing_abandons` on build/bug168: START held 120 frames gave 10 mismatches, then "host decode off". The game did not pause; the first decoded START went into the inputs but changed nothing.

**Change.** `HostDecodeHoldsStart` (from `HostDecodeKeep`) applies the hook's test at the read: P+'s branch at `0x801E6D24`, the word 2, not paused (`*(*(*(r13 - 0x4350) + 0x18) + 0x3C) != 1`), the channel's timer under 50. When all of these hold, START is taken out of the decode at +2 and +6. A decode never puts START into Ranked's inputs now, the same as before host decode. In Unranked (the word cleared) and Direct, START stays in.

**Tests.** New gtest `HostPadReadTest.AHeldStartIsTakenOutWhilePPlusHoldsIt`: timer under 50, START out and the pass matches; timer 50, START comes through; another channel's timer doesn't count; paused, word not 2 and no P+ hook all keep START. Passes with the other 10 `HostPadReadTest.*` / `HostDecodePadSlot.*` tests, 3 runs (build/bug173, from the working tree). Harness on that build: the same Ranked test passes, with 0 mismatches on the START holder, the decode still on and no pause. One earlier run timed out reaching the local accounts server at the set's settling step, after those checks; the rerun passed. `test_online_unranked.py::test_unranked_quits_without_a_pause` passes too (START held 120 frames, L+R+A+Y+START runback, L+R+A+START quit; 0 differed on both machines, decode in use). Not tested: Teams' 50-frame hold through to a pause, a real controller, macOS / Linux.

## Frames ahead with 3-4 players: the slowest peer, or the one furthest ahead (GitHub issue #4, 2026-10-27)

**Report.** GitHub issue #4 on brawlonline.net (and upstream GekkoNet #59, by the same reporter): `GameSession::FramesAhead` averaged the advantage over every connected remote, so in a 4-player game one peer's gap read a third as large on the other three. Upstream fixed it in GekkoNet #60 (merged 2026-10-24) by returning the largest advantage, the gap to the slowest peer.

**Cause, and why not upstream's alone.** Time sync (`HardTimeSync`, `UpdateTimeSync`, `UpdatePeerFollow`; `MachineSession::UpdateTimeSync`) drives frames ahead to 0. With the average, the peers ahead of a slow PC barely slowed down and the slow-peer follow never engaged, so they sat at GekkoNet's prediction window and stalled. The largest advantage fixes that, but when one peer runs *ahead* of the other three, those three read about 0 against each other and neither speed up nor catch up (with the average they at least saw a third of it), so only the leader's 0.5% slow-down closes the gap. Slippi's `CalcTimeOffsetUs` does the opposite, the smallest offset (the peer furthest ahead). Now: the largest advantage when this peer is ahead of some peer by more than half a frame (about the time sync's dead zones: 8 ms speed, 10 ms halt), else the smallest. With 2 players both are the one advantage, so 1v1 is unchanged.

**Tests.** The vendored GekkoLib compiled alone (steady_clock replaced by a simulated clock, logging stubbed) into a scratch exe running 3-4 sessions in one process over simulated links (RTT ± uniform jitter, inputs changing on a tenth of frames, delay 2), each paced by a copy of GameplaySession's time sync and follow with its constants, a Dolphin-like throttle (MaxFallback 100 ms, a stall's wait resets it) and a slow PC as a fixed cost per frame; old (average), upstream (largest), new (this); 3-5 seeds each, means:

| Scenario | Measure | Average | Largest | This |
|---|---|---:|---:|---:|
| 4p, P4 at 52 fps, 90 ms ± 5 | gap to P4 / stalls (4 peers, 40 s) / rollback depth / P1 following | 7.54 f / 15.2 s / 2.28 / 0% | 2.36 f / 0.71 s / 1.62 / 97% | 2.39 f / 0.73 s / 1.62 / 97% |
| 4p, P4 at 52 fps, 110 ms ± 15 | same | 6.55 f / 15.4 s / 2.55 / 0% | 3.04 f / 0.90 s / 2.18 / 97% | 3.04 f / 0.93 s / 2.18 / 97% |
| 3p, P3 at 52 fps, 90 ms ± 5 | same | 4.16 f / 0.64 s / 2.06 / 97% | 2.43 f / 0.45 s / 1.82 / 97% | 2.35 f / 0.47 s / 1.73 / 97% |
| 4p, nobody slow, 90 ms ± 5 | spread at GO (frame 120) / depth | 2.00 f / 1.17 | 0.76 f / 1.22 | 0.66 f / 1.08 |
| 4p, P4 starts 4 frames late, 60 ms | spread at GO | 2.01 f | 0.99 f | 0.78 f |
| 4p, P1 4.2 frames ahead at frame 200 | frames until all within 0.5 f | 856 | 1,226 | 67 |
| 4p, P1 6 frames ahead at frame 200 | same | 791 | 1,574 (one seed never in 30 s) | 136 |
| 2p, nobody slow / P2 at 52 fps | everything | identical in all three | | |

A threshold of 0 left one seed of the 4.2-frame jump at 1,328 frames (a ~0 advantage to an in-sync peer read just above 0); 0.25, 0.5 and 1.0 all closed it in under 400. Not tested: no Dolphin built or run (the shared build tree was left alone), so no real 3-4 player match, Other Games room or harness test; the slow PC in the simulator costs the same every frame, a real one does not.

## A CPU without SSE4.1 rounded single-precision madds differently (bug report #189, 2026-10-29)

**Report.** YOLO#63 (launcher 0.1.113, Windows 10, AMD Phenom II X6 1055T): "Too many desyncs, like 95% of matches". Their logs hold 23 games: 9 ended in a desync (Luigi, Jigglypuff, Ike, Roy, against 8 opponents, at game frames 524 to 7,874), 6 in a quit or the opponent leaving, 8 went to game set (7,340-13,018 frames). The Phenom II has SSE3 and SSE4a but no SSSE3, SSE4.1, SSE4.2, AVX, FMA3 or BMI.

**Cause.** `MAIN_ACCURATE_FMADDS` is on by default, so single-precision madds (`fmadds`, `ps_madd*`) go through `GeneratePsMaddEft` (`Jit64AsmCommon.cpp`, upstream Dolphin's code), which corrects a result's rounding when it is an even tie, `(result & 0x1FFFFFFF) == 0x10000000`. With SSE4.1 it compares the shifted result with PCMPEQQ (per 64-bit lane). The SSE2 fallback used PCMPEQW and then copied each lane's high dword over both halves with `PSHUFD 0xF5`: a lane whose two high 16-bit words matched in only one of them got half a mask (`0x0000FFFF` or `0xFFFF0000` per dword), and the rounding step added 1, or that part of -1, to a result that was no even tie. Now PCMPEQD: the shift by 35 leaves each lane's low dword 0, as in the constant, so comparing dwords and copying the high one is exactly PCMPEQQ. Also, the paired U16 quantized store's SSE2 fallback clamped to 0 before `MINPS`, so a NaN stored 0 there and 65535 with PACKUSDW. It now clamps after. The fallbacks of `HandleNaNs` (accurate NaNs) and SSE4.1's `fsel` and quantized loads compute the same as their SSE4.1 paths. `SetFPRF` was not checked; neither it nor `HandleNaNs` runs in a P+ session (FPRF and accurate NaNs are off), but both run in an Other Games session. Boot now logs `Host CPU: <model>,<id>,<flags>` (`Core.cpp`), so a report shows what the JIT had.

**Tests.** `gprb_session.py --preset typical --damage-ratio 0.5 --matches 2-3` (Fox vs Falco on Battlefield, then Mario vs Marth on Final Destination; region set gp-v26, single core), with both instances on a scratch DolphinNoGUI linked from build/anypick's libraries and a copy of `x64CPUDetect.cpp` that turns off the features named in `PPR_SCRATCH_OFF` for the joiner only:

| Joiner without | JIT | Frames | Desync |
|---|---|---:|---|
| nothing (control) | before | 20,994 | none |
| the Phenom II's features | before | 8,225 | frame 4,381 |
| the Phenom II's, FMA pinned on (software FMA) | before | 2,759 | frame 2,629 |
| FMA | before | 21,914 | none |
| FMA, FMA pinned on | before | 21,678 | none |
| all but FMA | before | 5,094 | frame 919 |
| AVX | before | 20,919 | none |
| SSSE3, SSE4.1, SSE4.2, BMI, AES, MOVBE, SHA | before | 8,833 | frame 4,971 |
| SSE4.1 | before | 5,831 | frame 929 |
| BMI | before | 22,436 | none |
| SSE4.1 | after | 21,578 | none |
| the Phenom II's features | after | 21,006 | none |

FMA alone did not desync, as expected: for single-precision inputs the product is exact in double, so a multiply and a separate add round like a fused one. Pinning FMA on (Dolphin's software FMA, `std::fma` per lane) cost 17-24% more game code per frame on a Ryzen 7 9800X3D, where the CRT's `std::fma` has the instruction to use. A real Phenom has to do it in software, and this one already ran 87% of frames late, so FMA is left to each CPU. New gtest `Jit64.PsMaddEftSameWithoutSSE41` generates the routine with and without SSE4.1 and compares them on hand-picked lanes (a lane with only one high word matching stays as it is; a real tie is rounded) and 20,000 random ones: it passes after the change and fails 12,113 comparisons before (scratch tests.exe linked the same way). Jit64.ConvertDoubleToSingle, Fres and Frsqrte pass with it. Not tested: a real CPU without SSE4.1, dual core, an Other Games session on such a CPU. Not known: the "performance" settings the player said they changed. Their Dolphin.ini and GFX.ini hold only defaults (besides DSPThread), and the zip has no GameSettings.

## Phase 35: a rollback runs in the throttle's sleep (bug report #195, 2026-10-30)

**Report.** REAG#158 (launcher 0.1.115, Fedora 44, Ryzen AI Max+ 395 / Radeon 8060S) sent a patch with measurements through the bug button: "P+ presentation latency can be improved". With present pacing (Phase 17) a frame's one sleep is the first throttle after its presented copy. A rollback's load and re-runs come after that sleep, at the loop top, and the frame after them keeps its schedule (`BeginRollbackBurst`, Phase 11), so their time made that frame's copy late, and the present hold (at most 8 ms and the CPU's slack, Phase 19) delayed the present by about the rollback's cost. The remote inputs that cause the rollback come in during the sleep, but GekkoNet took them only at the loop top. `MachineSession`'s `BoundarySleep` has handled this since bug report #152 (`docs/design/brawl-mods.md` 6.2); the P+ path had not.

**Change** (the reporter's, plus the slices below). `CoreTimingManager::SetPacedSleepLead` registers a lead provider. For the paced sleep only (the first `Throttle` after a presented copy, present pacing on), `PacedSleepUntil` sleeps toward the target less the lead and asks for the lead again every slice. `Gprb::Session::PacedSleepLead`, set while a network session runs, calls `gekko_receive`, and when `gekko_rollback_frames` is above 0 returns frames × `burst_ms_per_frame` + 1 ms (an average of the measured load and re-runs per frame back, weight 0.25, 5 ms before the first, as in `MachineSession`). The slack given to the present hold (`TakeThrottleSleep`) is what the CPU actually slept. `gekko_receive` only takes inputs in: its acks go out with the loop top's send, with the same advantage (the frame has not advanced), and the local advantage is still taken at the loop top's poll. The local controller of a rollback frame is read that much earlier (which made held buttons a frame longer or shorter: see [the next section](#held-buttons-a-frame-longer-or-shorter-after-a-rollback-players-2026-11-05)); other frames, and PCs that never sleep, are unchanged. As sent, the slices were 1 ms of `SleepUntil`, but the precision timer (on by default) spins the last ~1.02 ms of every sleep (`Common::PrecisionTimer`), so the CPU thread spun through the whole ~13.5 ms sleep: QueryProcessCycleTime during the match, ~4.0 → ~7.6 G cycles/s per Dolphin. The slices are now 1 ms OS sleeps, and the last 3 ms go to one `SleepUntil` as without a lead (~4.2-4.5 G cycles/s). `PPR_GPRB_RERUN_IN_SLEEP=0`: the whole sleep always (A/B). Telemetry: `rollbacks run in the sleep N (lead avg X ms), early wakes without one N` in the `gprb net:` lines, `gprb: rollbacks run in the throttle's sleep: on|off` at the start; `PPR_PRESENT_LOG` gains `throttle_start_ms`, `token_ms` and `tokens` (Brawl's end-of-render token 0xFFE0, from `LoadBPRegPreprocess`).

**GekkoNet's ping reads about half a frame lower** (this side reads the peer's answer during the sleep instead of at the next loop top; the peer still answers at its loop top): 104 → 96-99 ms on cross_country, 62-68 → 54-57 ms on typical. Input delay is picked from the control channel's round trip plus a frame (`GameRoundTrip`), so the delays picked do not change. `FollowTargetGap` adds the half frame back. The Ranked match quality tiers (180 / 220 / 300 ms, `PeerData.h`) are left as they are: the reading is now closer to the real round trip, so they are a few ms more lenient.

**Results.** `gprb_session.py --cpu dc --video D3D11 --platform win32 --minutes 2 --delay 1`, Fox/Falco Battlefield, Windows 11, D3D11, off / as sent / with the OS-sleep slices, interleaved, both peers (raw: `run/scratch-bug195/runs`):

| Link | Arm | Late after a rollback (of rollbacks) | Present hold avg | Present − due p50 | Screen hitches | CPU in match |
|---|---|---:|---:|---:|---:|---:|
| cross_country | off (2 runs) | 50-62% | 4.6-5.0 ms | −7.2 to −8.6 ms | 1.2-2.0% | ~4.0 G cycles/s |
| cross_country | as sent (2) | 13-18% | 2.0-2.7 ms | −10.4 to −12.3 ms | 1.5-1.9% | ~7.6 |
| cross_country | OS-sleep slices (2) | 15-20% | 2.0-3.0 ms | −10.3 to −12.1 ms | 1.5-2.3% | ~4.3 |
| typical | off (2) | 43-46% | 2.9-3.2 ms | −9.4 to −9.8 ms | 1.3-1.7% | ~4.1 |
| typical | OS-sleep slices (2) | 10-13% | 1.7-2.0 ms | −10.9 to −11.2 ms | 1.1-1.4% | ~4.2 |

Rollbacks and their depth were the same in every arm; the lead averaged 5.3-5.7 ms (cross_country) and 4.1-4.3 ms (typical) and ran 88-96% of the rollbacks in the sleep, with no early wake without a rollback. 0 checksum, pad and trace mismatches in all 19 sessions. Screen hitches did not improve here (the reporter's Linux runs halved them). `test_online_game.py` `test_direct_set_under_the_gameplay_session`, `test_opponent_leaves_in_the_middle_of_a_game`, `test_desync_ends_the_game_on_both[lan]` and `test_pause_quit_in_a_direct_match[bad_wifi]` pass on that build (scratch DolphinNoGUI linked against build/quality's libs, the plugin from HEAD). Not tested: macOS, the reporter's Linux with these slices, a slow PC (the reporter: a PC that never sleeps is unaffected), 3-4 players.

**Not done.** `BoundarySleep` (Other Games) sleeps in 2 ms slices of the same `SleepUntil`, so it spins about half of its sleep (since 2026-11-23 1 ms OS sleeps: `docs/design/brawl-mods.md` 6.2). The reporter's next step, presenting each pass's own picture at its end-of-render token (about a field less latency, or one more frame of delay per profile for shallower rollbacks), is a proposal only.

## A game that stops coming back to its loop top is logged (bug report #218, 2026-11-02)

**Report.** ZOC#684 (launcher 0.1.120, Windows 11, Direct against a friend): "whenever I spawn in, the game freezes and the music heavily speeds up. A few seconds after, my friend gets a disconnected message", in most games. All four games in the zip end the same way: `session running`, nothing for 2-10 s, the window closed, `replay: the emulation stopped at session frame 2`. No stall-tracer line: VI fields kept coming, so the CPU thread ran guest code that never came back to the loop top (as in bug #53's snapshot). The music racing fits a re-run pass (unthrottled; the audio's pause for it runs out). In every one of them the other player (host, ADAN#811) played a **Classic Controller** (`countdown buttons 0x1000`: the hold's type bits, not START). Bug report #202 (KZH#419, a room, the host frozen at session frame 2) had a Classic Controller opponent too, and #139's Classic Controller player (TORO#473, 0.1.105) saw its GameCube opponent go silent with inputs up to frame 4 ("peer timed out" at game frame 131, 0 rollbacks on its own side). On prod, games where only the host reported a disconnect at frame 9-16 are about 0.05-0.1% on every version; in 0.1.120 nearly all are ADAN#811's (14 in one evening, against ZOC#684), and ADAN's started on 2026-10-30 evening (0.1.115) after 48 clean games. Not reproduced: about 60 harness starts (Unranked and Direct, Classic Controller host and joiner against a GameCube controller, netsim 25 ms, input delay 1, random presses from the countdown, R.O.B. against Lucas, the GameCube side with and without its own emulated Wii Remote, PLUS at session frames 0-4, a Wii Remote dropping out at the start) never froze.

**Change.** A main loop watchdog (`GameplaySession.cpp` `OnField`, from `Core::Callback_NewField` on the CPU thread): once a session that drives the game loop (countdown, start barrier, running) has had no loop top for 1 s of emulated time, and again at 3 s, it logs `gprb: the game has not been back at its loop top for N s of emulated time (phase, session frame, pass i of n for frame f, re-run or presented, cpu_where): main thread at PC, lr, interrupts on/off, current thread, stack ...` and `gprb:   thread ...` for every guest thread (`ThreadReport`, shared with the pad watchdog), and `gprb: the game is back at its loop top after N s` if it returns. Emulated time, so the waits at the loop top (inputs, barriers, a paused Dolphin) never count. The next such report names the code the game is stuck in.

**Test.** `harness/tests/test_scratch_bug218_watch.py` (not kept): a Direct game whose main thread was sent through a stub that counts CTR down from `0x30000000` in fn_8001750C's place logged the report at 1.0 s (`main thread at 817c9f08`, the stub's `bdnz`, with the stack and 8 threads) and `back at its loop top after 1.2 s`; the other machine logged nothing. Scratch DolphinNoGUI (GameplaySession, GameplayRollback, Core, AsyncRequests, ReplayOverlayUI and OnlineSettings compiled with build/bug183's flags, linked against its libs). Not tested: the Qt Dolphin, macOS, Linux.

## The freeze at spawn: the frame buffer's slots after a load (bug reports #240 and #242, 2026-11-06)

**Reports.** KINU#556 (launcher 0.1.125, Windows 11, i7-9700K, RTX 2070 on Vulkan at 4x internal resolution with MSAA 2x and SSAA): "Consistent crash at game start against player Oli (Falco)"; three such games in the zip, two against a Classic Controller opponent (cc natalie). OIOL#629 (0.1.125, Windows 10): "crashing is more frequent when loading into games this patch", two room games. All five are the #218 freeze, and the watchdog above named the code: `session frame 1` or `2`, `pass 1 of 2` or `3 for frame 0, re-run`, the main thread asleep on the VI retrace queue (`805a0828`) in `VIWaitForRetrace` called from `gfFrameBuffer::sync`'s wait for a free slot (`0x80023B1C`, return `80023b20`), no thread runnable (`current thread 00000000`), the music racing on. Prod (12 days): games with only one side's speed report, a disconnect at frames 1-40, 0.05-0.28% per version, 0.12% on 0.1.125; nothing points at 0.1.125 itself.

**Cause.** Brawl's frame buffer (`gfApplication` +0x58, DOL .bss 0x805B5030; the region set has it since the 0x805B4E80 range) has two XFB slots: +5 the shown one, +6 the last copied, +7 the next to copy, +0xC + 8 × slot each slot's state (0 free, 1 copied, 2 drawn, 3 shown). At the render's start `fn_80023AE4` waits until a slot is free, arms GX's draw-done callback (`0x80023D90`, in GX's .sbss at r13-0x3B5C, outside the set), copies the EFB into the slot (1) and sets a draw done; the callback, once, marks the copied slot drawn (2) and disarms itself; the VI post-retrace callback (`fn_80023CA8`) shows a drawn slot (3) and frees the shown one. GX's callback, the GPU and VI are not rewound by a load; the slots were. A snapshot taken between a copy and its draw done holds that slot copied while GX's callback is armed. Once the callback has run, a load of that snapshot puts the slot back to copied with nothing left to mark it drawn: VI never finds a drawn slot, the shown one is never freed, and the re-run's copy waits for a free slot for good. After the start barrier the deterministic GPU thread raises a draw done as the CPU sends it, so the loop top saves never see one pending. The base snapshot comes earlier, though: a network session takes it at the start barrier (`InitialSave`) before `StartRunning` turns that mode on, while the GPU thread can still be behind (a heavy GPU setting, a new fighter's first draws or shaders at the end of the countdown). A rollback to frame 0 then loads it. That rollback happens when the opponent's first input is mispredicted, which is always the case for a Classic Controller, whose input carries type bits from frame 0 (#218, #202, #139).

**Fix.** Region set gp-v29 (the default) is gp-v28 with the slot bookkeeping excluded (0x805B5034, 0x20 bytes: +4 to +0x23), so the slots follow the GPU and VI they describe through every load. Nothing in the game's logic reads them, only the copy, the two callbacks and the screen capture's lookup of the shown slot.

**Tests.** `run/scratch/bug242/inject_session.py` (local, not kept in the tree): `gprb_session.py`'s two instances (cross_country, delay 1, dual core, Null video, run/bin/b233) with the host paused at random points; where its main thread runs outside the copy, GX's callback is disarmed and the last copied slot is drawn but not shown, it sets that slot back to copied and arms the callback again, as a GPU thread that is behind leaves it. The live game heals at its next draw done, and only a rollback to the next frame loads the injected state. gp-v28: 3 of 3 games froze (5 to 38 injections in all), each with the reports' watchdog lines word for word (`pass 1 of 4 for frame 545, re-run`, `stack 801e185c 801e8954 80023b20 8001791c 8001746c 80016f78 8000c934 800041a4` and the same eight threads), the other side ending with `peer timed out`. gp-v29 (the JSON passed as a path): 52 injections over 2 games, both to game set, 0 freezes, 0 checksum mismatches (4,412 and 3,248 confirmed frames), 0 pad mismatches. A sync test does not reproduce it (its re-runs save every frame again before it is loaded). Not tested: a real lagging GPU at the start barrier (a D3D11 pair at 6x with MSAA 4x and SSAA started cleanly), the Qt Dolphin, macOS, Linux.

## Held buttons a frame longer or shorter after a rollback (players, 2026-11-05)

**Report.** Players on Discord had been living with eaten inputs, which the Smooth setting seemed to fix. XTRM#355 had described it in bug reports #70 and #143 ("my L button feels unresponsive half the time ... full hopping when I try to wavedash").

**Cause.** Phase 35 (e0e8f3c2, 2026-10-30) ends a frame's paced sleep early when a rollback is coming, by its frames × the cost per frame + 1 ms, so the rollback runs in the sleep. The emulation from there to the loop top runs that much early too, and with it the SI poll whose read becomes the frame's local input (the host decode of the read just before the loop top). That read is ahead of its due time, so `ReadHostPad` takes the controller *now*: up to ~15 ms early on a rollback frame, on time on the next. Phase 31's even samples (each frame's one field after the last) were gone again: with a 59.94 Hz counter on the buttons (`test_diag_bug70.py` rtt130, 57 ms each way, auto delay 2, 65% of frames rolled back), 84.5% of frames took the next sample, 7.6% the same one again and 7.9% skipped one. A held button then lasts a frame longer or shorter than it was held (a short hop becomes a full hop, a wavedash's L lands a frame off), and a press shorter than a frame and a half can be missed. The same test passed at 99.54% when the host decode came in (Phase 33) and at 99.58% on today's build with `PPR_GPRB_RERUN_IN_SLEEP=0`. Smooth helps because it rolls back on far fewer frames: on prod (7 days to 2026-11-05, games over 3000 frames), at 50-75 ms Normal (delay 1) rolls back on 46% of frames and Smooth (delay 2) on 13%; at 75-125 ms 45-47% against 18-22%. Nothing else in the input path is wrong: re-runs take each frame's input from GekkoNet's buffer (the bytes the first run used; a difference would be a desync), bug report #204's logs (AION#678, "Inputs for the A button or jab periodically") show ~60 one-unit stick differences of the host decode in ~1.2 million checks and no lost reads, and waits for the peer (where a press made and released during the wait is not seen) are ~1 a minute on prod.

**Change.** A frame whose paced sleep ended early (`State::paced_lead_ms`) defers its local input (`ArmDeferredLocalInput`, GameCube controller, delay of 1 or more, no early input): the loop top does not add it, GekkoNet updates and the rollback runs, and at the start of the presented pass `TakeDeferredLocalInput` reads the controller again outside the SI (`Gprb::HostDecodeReadAt`: the channel's source as the SI last read it, at that read's due time, waiting for it when up to 17 ms early, from the history when late; the same decode, light presses and START hold as the SI read's) and adds it for the frame the loop top would have (`gekko_add_local_input_at`), then sends it with the frame's datagram (the loop top's `GekkoBatch` is held until then, as for a Wii controller's early input). The loop top's read stays the fallback: when the decode is not in use, when no frame runs (a wait for the peer: it goes at once), when a live delay change moves the frame, and at the next loop top if the presented pass never came. The due time is the SI read's, not the loop top's (`ScheduledHostTime` there is ~0.9 ms later, as Brawl polls just before its loop top): with the loop top's, 96.0% of frames took the next sample. The local input of such a frame is now as old as on a frame without a rollback and goes out at the same time as before Phase 35; the present is unchanged as long as the re-runs end before that due time (else no wait). `PPR_GPRB_DEFERRED_LOCAL_READ=0`: never (A/B). Telemetry: `read after a rollback N (declined N)` in the `gprb net:` pad reads; `D` lines in `PPR_GPRB_PAD_READ_LOG`, and `deferred` reads.

**Results.** `test_diag_bug70.py` rtt130 on a DolphinNoGUI of the working tree (build/bug183): 99.35% (2,156 steps: 4 the same sample, 10 skipped) and 99.64% (3,583: 1 and 12) of frames one sample after the last, against 84.5% before; every frame whose sleep ended early took the late read (A 331-375 per 600 frames, B 600 of 600), none declined; 0 desyncs on both sides; no `the deferred local input ... was not taken` warning. Not measured: the interleaved A/B of presents and late frames against Phase 35 alone and of the opponent's rollback depth (the disk ran out; another session's two Dolphins shared the CPU during the one run kept), `lan`, the online game tests, a real controller or Wii U adapter, macOS, Linux, 3-4 players.

**Off in launcher 0.1.124 (4b07d510), on again since** (bug reports #233-#237, SKI#549, launcher 0.1.123: "insane framerate stutters (down to 0 fps for ~1s+) after the latest update"). 4b07d510 turned it off for waits for the peer of 0.8-1 s, every few seconds, in that player's games; with it off (0.1.124, 0 reads after a rollback) their games froze the same way (#235-#237: 770-850 ms waits). Those waits are the player's link. From their side the peer's state messages came every 50 ms or less while the peer's inputs stopped advancing, and the peer waited as long (speed_reports: BOOB#421 18.0 s, SKI#549 15.9 s in one game). Each opponent's other games had none (CARR#17 0 of 12, MYST#27 0 of 23, PAWG#68 1 of 9). In #236 GekkoNet dropped the peer after 7.2 s with nothing from its GekkoNet while its state messages kept coming, and the player's connection to the server was lost at the same moment (mm: their connection closed 14 times that evening, 1-3 a day before). That is `test_a_wait_for_inputs_names_the_silent_player` with this player's packets to the peer dropped (below). The prod numbers 4b07d510 rested on came from a few players: without the games of SKI#549, SUNK#833 and BAKU#561, and without each player's first two games on a version, games with over 1.5 s of waits were 1.47% on 0.1.123 against 1.49% on 0.1.122 (jitter up to 10 ms) and 11.9% against 16.1% (more), screen hitches 0.026 against 0.027, late frames after a rollback 0.049 against 0.046. Every version's first two games per player have more waits (the compiled shaders on disk are tied to the build, `LinearDiskCache`'s header). The defect the read did have: `TakeDeferredLocalInput`'s wait for the due time counted in the rollback's time (`burst_t0` to the presented pass), which is `PacedSleepLead`'s estimate per frame back, so the lead grew towards the wait's 17 ms limit on a side that rolls back every frame. Now the wait moves `burst_t0` on by its length, and it runs without `s.mutex` (the net thread takes it for every datagram). `test_diag_bug70.py` rtt130 on a DolphinNoGUI of this tree (build/b233): 99.17% and 98.71% of frames one sample after the last, B's lead 3.7-4.7 ms (12.6-15.8 ms before this, 3.9-4.3 ms with the read off), 0 waits; with `PPR_GPRB_DEFERRED_LOCAL_READ=0` 85.04%.

## dolphin.log is written on its own thread (bug report #257, 2026-11-08)

**Report.** KLON#285 (launcher 0.1.129, Windows 11, i7-14700K): "not adlp but the three prior matches, two in ranked and one in unranked all had TERRIBLE connections". Two of the three were links. QAC#372 (Ranked): 97-101 ms, delay 3, rollbacks on 27-31% of frames at depth 1.00, no late frames, which is what that distance plays like. BELL#214 (Ranked): jitter 20-37 ms both ways, 30-39 waits a game (2.3-3.1 s), rollbacks up to 7 deep; BELL's next games against THEB#789 had the same (jitter 15-41 ms, 2-12 s of waits), so it was BELL's link. CYBE#723 (Unranked) was clean (30-40 ms, delay 1, no waits on KLON's side) until KLON's own Dolphin stopped for 2.4 s: the stall tracer had the CPU thread with 0 ms of CPU in ntdll's syscall 8 stub (`NtWriteFile`: its other stalls sit 44 stubs further on, in syscall 0x34, `NtDelayExecution`), between the `gprb net:` line and the `gprb input:` line logged right after it, with nothing between them but the write of the first. CYBE#723 saw 2.3 s of waits and quit that game and the next. Each line of dolphin.log went to the file on the thread that logged it, flushed (`FileLogListener::Log`, logging on by default since afaa5de2), so a disk that held a write (another program's scan, a busy or sleeping drive) held the emulation. The same stack (`KERNELBASE+0xb1fbd < ucrtbase+0x1d517`) is in the logs of bug reports #38, #111 (13.7 s, in a menu), #115, #190, #197 and #198.

**Change.** The file listener appends each line to a buffer and a writer thread ("Log writer") writes and flushes it, rotating the file as before. A write of 250 ms or more adds `dolphin.log: a write took N ms (the lines before this one; nothing waited for it)`. Above 8 MiB waiting, lines are dropped and counted (`dolphin.log: N lines dropped here ...`). Before the process ends without returning (the stall tracer's exit of a stuck emulation, an abort on a panic alert, the harness's crash report), `LogManager::Flush` waits up to 2 s for the file to have every line logged so far. A normal exit writes everything at the LogManager's shutdown. A crash without the harness can lose the lines of its last moments that the writer has not reached yet (normally none: it writes as soon as a line comes). `PPR_LOG_WRITE_DELAY_MS` (tests): each write waits that long first.

**Test.** `harness/tests/test_scratch_bug257.py` (not kept): a Direct game with every write of one player's dolphin.log held 1.5 s (`PPR_LOG_WRITE_DELAY_MS=1500`). DolphinNoGUI built from HEAD plus this (its own worktree and build dir; run/bin/bug257): both players' 600-frame windows took 10.0 s (60.0-60.1/s), no waits for the peer, and the file had the `a write took 1500 ms` lines. HEAD's synchronous writer with the same hook (run/bin/bug257-before) never reached the first menu in 120 s: each of the boot's lines held the thread that logged it 1.5 s. The Dolphin unit tests pass except the 7 that fail on main too (IniFile, PatchAllowlist, PageTableHostMapping MemChecks, four HostPadRead). Not tested: the Qt Dolphin.exe, macOS, Linux, a real disk that holds a write.

## Re-run passes nobody sees hide the scene's layers (GitHub issue #26, 2026-11-08)

**Why.** A re-run pass costs as much as a presented one: Brawl draws every pass. A pass's picture only reaches the screen through the next pass, whose render starts by copying the EFB to an XFB (Phase 28: `fn_80023AE4`), and a re-run pass's copy is never shown. So of an update's re-run passes only the last one's picture is seen (the presented pass copies it); every earlier re-run pass draws for nothing. Phase 28 skipped `gfTaskScheduler::render` in those passes and was not deterministic: nw4r::ef frees dead effects as it draws them.

**Change** (`GameplaySession.cpp`, `ResimHide`). In a re-run pass that another re-run pass follows (`i + 2 < adv_count`; in replays since 2026-12-18 a pass whose next frame is unseen too, below), the session clears the game's own switches before the pass runs: each scene layer's draw bit (`gfSceneRoot` = `*0x8059FF80`, flag byte `+0x399 + 0x18 * layer`, bit 0x80, nine layers: stage, fighters, items, tags) and the shadow pass's bit (`+0x464` bit 0x40, which `renderXlu` tests before `fn_8000F4F0`). In `fn_8000E214` the 0x80 bit gates the layer's whole g3d work: inserting its group into the layer's ScnRoot, its CalcView, GatherDrawScnObj (frustum culling), ZSort and DrawOpa/DrawXlu calls (`fn_801ACBEC`, `fn_801ACC64`, `fn_801ACD50`, `fn_801ACE98`; CalcWorld, the bones hitboxes use, is not among them), and removing them again. The layer's effect draw has its own bit (0x20) and still runs, so the effect system frees what it frees when it draws. At the next loop top, before the save and any load, and in `EndRunning`, each byte goes back to what it was, unless the game wrote that byte during the pass (then the game's value stays). No snapshot holds a cleared bit. `gprb_status` counts `resim_hidden_passes`; `PPR_GPRB_RESIM_HIDE=0` turns it off for A/B runs. Only P+'s gameplay session (Ranked, Unranked, Direct, P+ rooms) does this; replays, highlights, spectating and Other Games (`MachineSession`) never hide anything. The change is local to each machine, so builds with and without it play together.

**Speed** (this PC, Null video). `gprb_mispredict.py` FD Mario/Marth recording, distance 7 (5 of an update's 6 re-run passes hidden), 6 random-order rounds: wall time per frame 11.00 → 8.77 ms (−20%, per-round ratio 0.78-0.81; the issue measured 10.91 → 7.86 ms), a re-run pass 1.47 → 1.10 ms, its game code 0.98 → 0.55 ms, granules per save 8,284 → 4,107. A save costs ~0.05 ms more and the presented pass's game code ~0.16 ms more (the first pass drawn after hidden ones). Two-instance sessions in which both machines pick on or off at random for every update (rollback cost by depth, pooled):

| Link | depth 1 | depth 2 | depth 3 | depth 4-7 |
|---|---|---|---|---|
| typical | 2.10 → 2.10 ms (n 1312/1288) | 3.81 → 2.93 ms (−23%, n 167/167) | | |
| bad_wifi | 2.04 → 2.06 ms (n 463/434) | 3.78 → 2.94 ms (−22%, n 216/205) | 5.67 → 3.68 ms (−35%, n 39/52) | −28 to −39% (n ≤ 8) |

Depth-1 rollbacks gain nothing (their only re-run pass is the one that is seen). The issue's own sessions: −17% at depth 2, −26% at 3, −33% at 4.

**Checks.**
- Coverage sweep (`gprb_sweep.py`, gp-v28, distance 7, ground truth from each run's flattened pass log): 108 runs equal to their ground truth: forced Final Smashes 7/7, items 6/6, Smash Balls 6/7, every character against Fox 41/41, 3-4 players (free-for-all, teams, mirrors, items, forced Final Smashes) 22/23, stages 19/21 (all 15 legal ones). The others: two crashes on the menus before the match (stages 0x2A and 0x43), and a drift (`f-samus-zero_suit_samus`, game frame 1462, `g_mtRand`) and a hang (`npi-mario-marth-pikachu-diddy_kong`, session frame 4835) that replay the same from their pass logs with hiding off: they are not this change's.
- Two-instance sessions: 4 with one machine hiding and the other not (bad_wifi, both directions) and 4 with both switching at random per update (typical, bad_wifi): 0 checksum mismatches, traces equal.
- Screen KOs (the camera places the fighter; the 16:9 desync): every KO off the top made a screen KO (`0x8087C314` nop, as `test_screen_ko_camera.py`), up smashes at damage ratio 2: 3 in distance-7 sync tests and 9 in bad_wifi sessions with one machine hiding, 0 desyncs.
- Not byte-identical. A region-hash sync test finds, after the last (drawn) re-run pass, 130-200 more 4 KiB chunks differing from the frame's first run than without the change: render-side state the hidden passes did not update (ScnObj visibility flags and counters of items, effects and the HUD, the draw lists' order, a camera-facing object on Pokémon Stadium 2, fighters' model data, g3d globals). No list pointer or allocation differs (Phase 28's effect heap did). None of it is in the checksum and none reached the fighters or the RNG in any test; game code that decided something from what was culled or drawn would desync.
- The picture. Every presented frame dumped (D3D11, `Graphics.Settings.DumpFramesAsImages`) on the FD recording at distance 7: the same build without hiding twice is pixel-identical (843/843 frames); with hiding, 550 frames differ by HUD animation phase and effect alpha: the damage counter's pop, the timer's glow, the song title's fade, hit effects (64 frames by 16 levels or more, the worst 411 pixels by 106 on the edge of a damage digit). No layer is ever missing: a hidden pass's picture is never shown.
- The flag bytes: the game wrote none of them during a hidden pass in ~4.1 million (it sets the shadow bit again at game set, which is kept). A game write that cleared a bit during a hidden pass would be undone by the restore; none was seen.
- `harness/tests/test_resim_hide.py` (the issue's): distance-4 sync tests on Battlefield, on Final Destination with items and on Pokémon Stadium 2: 0 desyncs, every bit and copy slot back after the session.

**The EFB copies (bug report #269, 2026-11-10).** "Screen on the back of PS2 was flickering when the camera was focused on a character." The draw loop (`fn_8000E214`) copies the EFB into a `gfCopyEFBMgr` texture after a layer when `+0x4F8 + 2 * layer` is on and `+0x4F9 + 2 * layer` holds a slot (`getEFB`; P+ arms slot 1 after layer 3 and slot 0 after layer 7, on every stage), and the layer's draw bit does not gate it. The next pass draws with that copy: Pokémon Stadium 2's big screen shows slot 1 when it shows the fighters, and models (`soModelModuleImpl`, `fn_27_88E4`) and effects (`fn_8005F338`, `fn_80064398`) can sample it too. So a hidden pass copied a scene with nothing drawn, and the last re-run pass, the one players see, showed it: on PS2 the screen went grey with no fighters and no stage after every rollback of 2 frames or more. Hidden passes now also write slot -1 (no copy) into each armed layer's slot byte, put back like the bits: the texture keeps the last drawn pass's picture, which can be one frame off during a rollback. `getEFB` only sets the copy's GX registers, issues the copy (into the CopyFB heap, never hashed) and sets `isValid`, which is already 1. Check: every presented frame of a 7,066-frame PS2 Peach/G&W recording, distance 3 (one hidden pass per update), at 640×480: without the change the screen was grey from frame ~850 to ~2,700 while it showed the fighters (the reference without hiding showed them); with it, frames differ from the reference only inside the screen, by its picture's age (e.g. frame 1501: no pixel outside it).

**Playback fast-forwards (2026-12-18, board card: a spectated game on prod sought to its end at about 1.5x on a fast PC).** A replay or spectated game runs one frame an update, so `i + 2 < adv_count` never held there and every frame of a catch-up to live, a seek or a highlight's fast-forward drew the whole scene. Dolphin runs those passes at several hundred a second anyway; EmissaryRecomp's GX thread took ~8 ms a frame (her playback recomp's log: `GX thread busy 8.5 ms` a frame, the game thread waiting 4-7 ms at `end_frame`, a `[vi] slow frame` of 110-170 ms for each 15 or 30 frames run), so the run went at the GX thread's pace. Now a playback pass hides too when it runs unseen and so will the next frame (`PlaybackFrameUnseen(frame + 1)`: before `ff_until` and not one of the frames shown on the way, every 15th of a live game, every 30th of a highlight's or long seek's fast-forward). The frame before a shown one, and the target's, still draw, so the shown pictures and the EFB copies they use are fresh. Measured (2026-12-19, this PC, a recomp v0.7.29 built with this core, `PPR_GPRB_RESIM_HIDE=0` for the before; a 4.5-minute P+ room replay from prod, a seek from 5 s in to 2 s before its end, through the launcher's comm file): at her playback recomp's video settings (2.25x resolution, 4x MSAA, outlines 3, 240 fps Predict) 96.2 s → 25.7 s (2.7x → 10.2x game speed); at the recomp's defaults 26.4 s → 18.3 s (9.9x → 14.2x). Every frame was checked against the file's checksums in all four runs, none differed. A live game's catch-up shows twice as many frames (every 15th), each drawn at the window's settings, so it gains less.

## A light L or R press went by P1's controls on every other player's machine (bug report #283, 2026-11-11)

**Report.** ASAS#65, launcher 0.1.137, Windows 10, a GameCube controller on the Wii U adapter: "I have jump set to r and usually id be able to fullhop using the light press, but it doesnt work online at all. the input works completely fine offline in training mode." They played 17 of their 25 logged games as P2 (`at the barrier (P2 of ports 0x3`), always on controller port 1. Their logs have no `+03:20/00` decode mismatches: the decode and the pad thread agreed, both without the press.

**Cause.** P+'s light-press hooks (bug report #143 above: 0x80029700 / 0x80029708, `lbz r0,-0x26B0(r6)`) read the layout of the pad being read, `g_PadConfig + pad * 0xC`. Online, the match puts each player's controls at their in-game port's pad (online_match.cpp's ipPadConfig hook, `s_portPad`), the same on every machine, but a session plays the local controller's pad (`local_pad`, the port that pressed START) as the player's in-game port (`local_slot`). A P2 on controller port 1 had their pad 0 read with P1's layout: with P1's R on Shield (the default), a light R press never pressed R, though P2's R on Jump made a hard press jump. Offline, Training's pad and port are the same. The other way round, a P2 on Shield got light presses of P1's off-Shield triggers.

**Change.** The session tells GameplayRollback which port its local GameCube pad plays (`SetHostPadPlaysPort`, from CreateGekko to EndRunning). The host decode takes that port's light presses (`LayoutPadOf`), and `PadsOnPadThreadUpdated` corrects the pad thread's pass of that pad before it is kept or checked (`FixLightPresses`): a trigger at 45 or more after the origin presses its button when the port's layout has it off Shield, and a press that only the pad's own layout made goes unless the SI read behind the pass (its decode entry's `raw_buttons`) pressed it digitally. With `PPR_GPRB_HOST_DECODE=0` there is no such read and that press stays. Players whose port is their pad (hosts on controller port 1) and players on the same layouts see no change. Guest memory is untouched: the corrected pad is only the local input GekkoNet sends.

**Tests.** gtests `FixLightPresses.APadPlayingAnotherPortTakesThatPortsLightPresses` and `HostPadReadTest.ALocalPadPlayingAnotherPortGetsThatPortsLightPresses` (P+'s hooks in place, pad 0 on Shield, pad 1 R on Jump, pad 0 playing port 2: a light R press is in the decode and the pass, which still match; swapped layouts: a light press goes, a digital one stays), with the other HostPadRead and HostDecodePadSlot tests (13 pass; a scratch tests.exe from build/v6's objects). Not tested: a two-instance session, a real controller, macOS / Linux.

## Input suggestions: a press reaches the other players between frames (GitHub issue #35, 2026-11-17)

The game reads a controller once a frame, so a press made just after a read waits almost a frame
before its input goes out, and meanwhile the other players predict the old input and later roll
back. Now, when the local GameCube controller changes in a way that can start an action, the change
goes to the other players at once as a suggestion ('S' datagram, `Gprb::Suggest`), tagged with the
frame whose read will first see it (from the reads' scheduled instants). A machine that has to
predict that player uses the newest suggestion for the frame instead of the last input
(`gekko_add_input_suggestion`). Suggestions only change predictions: every prediction is still
checked against the real input, so the game always runs on the real inputs and no checksum,
replay or spectate stream changes. This is Arte's "subframe rollback" (Kristal, 2021), the same
design as Slippi 3.7's input suggestions and Melee Unlocked's early inputs.

- **What goes out** (`Meaningful`): a press or release of A, B, X, Y, Z, L, R, Start or the D-pad
  (P+'s taunts); a trigger crossing P+'s light shield (45); a stick crossing a line P+ compares it
  with, either way; the C-stick starting an input, ending one or changing the attack it makes.
  The map is P+ 3.2's own, read off its code (ipPadConfig's stick conversion, soController's flick
  counters, the common Fighter.pac's PSA and P+'s codes, with P+'s fighter constants) and checked
  in the game (`harness/tools/pplus_stick_lines.py`). The main stick past a length of 100 is first
  scaled to 100, as the game does; then x (either side) 28 dead zone, 30, 32, 34 flick (a dash
  needs 71 within a frame of passing 34), 37, 47 pivot, 59, 61 run, 68, 71 dash, 73 roll, 78
  forward smash, 83, 92; y up 28, 30, 54, 59, 62 tap jump from a dash or run, 68 tap jump, 71 up
  smash; y down 28, 37, 54, 59, 61 crouch, 64, 65 fast fall, 66 UCF shield drop, 68, 69 platform
  drop, 71 down smash, 73 spot dodge, 78 UCF spot dodge. The C-stick is an input past a radius of
  50 (36, 36 on a diagonal); the attack's direction is which axes of trunc(32 x its direction)
  leave the dead zone; shield buffers read each axis at 51. Stick noise inside a zone is never
  sent. `PPR_GPRB_SUGGEST_RULES=all|cross|follow` (unset, each session's input format has its
  own, `Format::follow_ups`: `cross` here; `follow`, which adds the later changes before the
  frame's read at most one every 2 ms, is what the 16 lines first measured from idle needed, and
  what Other Games' coarse lines keep).
- **Who sends**: a GameCube adapter's reports (the adapter thread's hook), or for a controller
  mapped in Dolphin a sampler thread at 1000 Hz (it samples whether or not a peer takes
  suggestions: its samples are also the pad's past for a read behind schedule, `Suggest::MappedAt`;
  on a 1 ms grid; on Windows it waits on a high-resolution waitable timer: `sleep_until` rounds
  up to whole milliseconds there, and the sampler got about 440 Hz until PR #69). Wii
  controllers send none but use the others'.
- **Old builds**: a player says in its state message that it takes suggestions (`sg`); nobody
  else gets any, and a build without them plays as before.
- **Trust**: each suggestion is judged once against the real input of its frame
  (`gekko_set_suggestion_judge`, `Suggest::WorseCost`): a wrong button the last input had right
  costs 3, a stick or trigger on the wrong side of a line where the last input was on the right
  one costs 1; a bucket drains one per frame and holds a point for 200 frames; over 15 points the
  player's suggestions are not used for the rest of the session (Slippi's rule, weighed by zones
  instead of bytes: a stick that jitters by a unit made honest suggestions "worse" by bytes). A
  lying peer (`PPR_GPRB_SUGGEST_LIE=1`) was cut off within seconds.
- **Measured** (harness, Direct games through netsim, each player replaying one port of a real
  Unranked game's inputs at random points between reads; 4 games each, on/off at random):
  frames whose fighter action differed between what was shown and what the rollback ran
  (`gprb_status` `pops`, new): -47% at 40 ms (delay 1), -42% at 25 +- 6 ms, -19% at 80 ms,
  -32% at 110 ms (delay 2), -22% at 170 ms (delay 3), -22% with Wi-Fi interference bursts.
  Rollbacks per input change -3..-14% (over 90% of rollbacks change nothing on screen: a stick a
  few units off). +17-18% packets (~11 suggestions a second a player). Smoothness the same on
  clean links. On links whose delay is drawn per packet with a heavy tail (in-game jitter
  40+ ms, already 2-7 s of waits a minute, 0.38% of prod's games in Nov 2026) frames come out
  less evenly (present interval sd +25-50%), caused by the extra packets themselves (receiving
  them unused did the same; sampling without sending did not). 85 games, 719,657 confirmed
  frames compared, 0 mismatches.
- **P+'s whole map** (PR #70, `cross`, against the 16 lines with `follow`; harness, Direct games
  through netsim, both players replaying bug report #50's inputs, pairs of games with one seed for
  both, order random; four 45 s segments a game: 70 ms with delay 1 and 110 ms with delay 2, the
  sticks set at once at a random point between reads, or moving in a straight line over 35% of a
  field, set about 1,000 times a second): frames whose fighter action differed from what was
  shown, sampler at ~460 Hz (8 pairs) -5% / -12% (70 / 110 ms, sticks at once; 7 of 8 pairs
  better at 110), -7% / -6% (moving); at 1000 Hz (PR #69, 4 pairs) -9% / -9% (4 of 4 at 110),
  -7% / -1%. Rollbacks unchanged, but +1% with moving sticks at 110 ms (4 of 4; without the
  follow-ups a prediction's bytes are further off). Suggestions +20% with sticks at once
  (11.5 -> 14 a second a player) and +9-12% with moving sticks (460 Hz 24.7 -> 27.0, 1000 Hz
  31.2 -> 34.9); the PR's offline model said fewer. For scale (3 games, the first 3 seeds,
  460 Hz): suggestions off 34-37 such frames per 1000, the 16 lines 27-31, the map 25-30. In the
  game (`pplus_stick_lines.py`): fast fall from 65, tap jump out of a run from 62, the C-stick on
  a diagonal from 36, as the map says; roll and spot dodge out of shield came only from 77-79,
  and not every time, so their 73 is unconfirmed (a wrong line is only a suggestion too many or
  too few). The filter 1-11 ns, the judge 16-30 ns. 27 games, 342,253 confirmed frames compared,
  0 mismatches.
- **Cost**: GekkoNet +60-90 ns per remote player per frame; the filter 7 ns, the judge 11 ns;
  the mapped-controller sampler ~10 us a sample (about 1% of a core at 1000 Hz; 26-36 us, about
  3%, on a PC busy with other Dolphins) and the SI device update's p99 +6-14 us while it runs
  (measured at 460 Hz). A change waits 0.6 ms on average before a sample sees it (1.2 ms at
  440 Hz); "gprb suggest:" and `gprb_status` give the rate, that wait and the longest gap.
- **Not tested**: real controllers and adapters (a digital controller on an overclocked adapter
  can report stray states, per Arte; the judge then stops following it), macOS / Linux / Steam
  Deck in a game, 3-4 players beyond sync (a 4-player session stayed in sync).
- **Other Games** (2026-11-19): whole-machine sessions send and use them too, with their own
  input format and game-independent rules (`docs/design/brawl-mods.md` §6.2): their own copy of
  the 16 lines, every button, and `follow` by default, so P+'s whole map (PR #70) changes nothing
  there.
- **EmissaryRecomp** (2026-11-26, `docs/design/brawl-online-core.md` §10.5): a recomp player sends
  and uses them too. The recomp hands the core every read the game gets (`EngineHostPadRead`: the
  instant, the host decode) and looks at its controllers on its game thread while it waits for
  the next field (`Suggest::Sample`), about 550 looks a second over a whole game.

## A PC that hitches no longer holds every frame 8 ms (bug report #314, 2026-11-18)

**Report.** KLON#304 (launcher 0.2.5, Windows 11, i7-14700K, NVIDIA): "craaaazy frame drops during game 1 vs bobby big ballz. it got better after". In Ranked game 1 (Smashville), for about 2.5 minutes (frames 1800-11400), 40-230 of every 600 frames were late (by up to 300 ms), rollbacks cost up to 191 ms where they cost ~2.5 ms before and after, and the `gprb frame cost:` lines' "GPU thread busy" went from ~6.5 to 12-14.5 ms. Bug report #311 (the same PC, a day earlier) had the same minute. "presenting" is the present hold plus the swap (`FrameProfile`), and the `gprb net:` lines' "held ... avg" matched it (7.2-7.8 ms against ~1.5 in clean games). The GPU's own work (busy minus presenting) rose only 1.5-4.5 ms, and a stall trace had the GPU thread inside the NVIDIA driver for 250 ms: the GPU or its driver hitched, which is not ours. But the hold made it worse. With a few late frames a second, the 95th percentile of the last 120 arrivals was always one of them, past `HOLD_MAX`, so every frame was held the whole 8 ms: 6 ms more delay on every frame, and the re-runs of rollbacks waited for the GPU thread asleep in the hold ("waiting for the GPU thread" 1.5-7.2 ms a re-run frame against 0.2-0.5).

**Change.** `PresentStats::HoldOffsetMs`: the percentile leaves out the window's stalls, arrivals a field (16.68 ms) or more after the window's median. A hold moves the other frames by at most 8 ms, so such a frame is a repeated field whatever they do. Frames up to a field behind the median still count (a slow PC's late rollbacks: the hold still evens them out). The line is from the median, not the due time, since where a PC's frames come against their due times depends on its slack (here 98% of them 5-12 ms before it, so an "8 ms after the due time" line would already sit 20 ms behind the typical frame). A window that is mostly late (a PC behind its schedule, Phase 19) is that PC's pace, not stalls, and holds as before; a window with fewer than 20 arrivals left holds nothing. A first version left out arrivals more than 8 ms after the due time; it measured about the same under stalls (late frames 54.7 → 36.9 per 1000, hitches 106.6 → 69.6, 6 pairs) but leaves the median's place out. `PPR_PRESENT_HOLD_STALL_MS=<ms>` sets the line (A/B; `0`: every arrival counts, the hold before). `PPR_TEST_GPU_STALL=<stalls a second>,<min ms>,<max ms>[,<ms every frame>[,<seed>]]` (tests) makes the video thread sleep before a present, as a GPU or driver that hitches does.

**Measured.** `gprb_session.py` (D3D11, dual core, windowed, delay 1, two matches a run), pairs of runs with one stall seed, old and new back to back in random order, the stalls on the host only. Scratch DolphinNoGUI linked against `build/i35` (HEAD of 2026-11-18), scripts and runs in `run/scratch/bug314` (driver `ab314.ps1`, analysis `an314.py`, `paired.py`, rule replay `cf2.py`). The PC had other sessions' launcher dev servers and playback Dolphins running, so the no-stall conditions swing between pairs. The host, per 1000 frames (present − due: each present against its frame's due time in the `PPR_PRESENT_LOG` trace; 60 Hz: presents not in the refresh after the previous one's on a modelled 59.94 Hz screen):

| Condition (pairs) | Hold avg | Present − due p50 | Screen hitches | 60 Hz misplaced | Late frames |
|---|---|---|---|---|---|
| Report-like: 0.8 stalls/s of 20-120 ms, +2 ms GPU a frame, `typical` (6) | 5.43 → 1.49 ms | −4.4 → −9.8 ms | 101.5 → 72.2 | 14.7 → 11.7% | 38.0 → 37.2 |
| Heavy: 1.5/s, +3 ms (3) | 6.98 → 2.23 ms | −3.1 → −8.3 ms | 162.4 → 126.2 | 20.6 → 16.8% | 95.6 → 60.4 |
| Light: 0.2/s of 10-60 ms (3) | 1.22 → 1.12 ms | −11.7 → −11.6 ms | 11.5 → 11.6 | 4.4 → 5.5% | 13.2 → 18.3 |
| No stalls, `typical` (4) | 1.49 → 1.02 ms | −12.1 → −12.2 ms | 9.5 → 4.0 | 4.3 → 3.2% | 10.1 → 7.0 |
| Slow PC: host on one core (2 threads), `cross_country` (7) | 1.91 → 1.65 ms | −11.5 → −11.5 ms | 18.6 → 19.9 | 5.4 → 5.0% | 21.1 → 26.4 |
| Slow rollbacks: host passes +5 ms (`PPR_GPRB_TEST_FRAME_COST_US`), `cross_country` (4) | 3.87 → 3.92 ms | −5.9 → −5.7 ms | 76.3 → 76.0 | 10.5 → 10.1% | 699.8 → 695.6 |

Under stalls the hold, the delay, the hitches and the modelled screen improved in every pair (6/6 and 3/3; paired t 12-46), and with heavy stalls the late frames (t −6.1) and the rollback cost (3.97 → 2.33 ms avg, max 97 → 13 ms) too; the other player's late frames and hitches went down as well (heavy: 3/3, report-like: 5/6). Elsewhere nothing changed beyond the noise (|t| ≤ 2.1, signs mixed): replaying both rules over the same recorded arrivals, they gave a different hold on 2-8% of those frames (0.04-0.2 ms on average) against 36-39% under stalls. 79 runs, 372,664 confirmed frames compared, 0 checksum mismatches, no trace divergence (the hold is host timing only: nothing the game computes changes).

**Tests.** New `PresentHoldTest` (9: without stalls the offset is the old one for 2,000 random windows; late rollbacks within a field still count; stalls a field after the median are left out, just under it counted; a PC behind its schedule as before; under 20 left, no hold; only the window is read). Dolphin unit tests: 1,664 pass, the 3 that fail on main fail (IniFile, PatchAllowlist, PageTableHostMapping MemChecks). **Not tested:** a real GPU or driver that hitches (the reporter's), VSync, fullscreen, a real slow PC, macOS / Linux / Steam Deck, the Qt Dolphin.exe.

## A video thread that fell behind skips pictures to catch up (bug report #469, 2026-12-04)

**Report.** BIM#599 (launcher 0.2.31, Windows 11, i9-9900K, RTX 2080, Direct3D 11, 4x internal resolution, MSAA 2x): "everytime im mid game and i tab out, the rest of the game justt becomes super laggy when i tab back in until the match ends and resets". In their logs each tab-out is 0.3-0.7 s without an emulated field (the stall tracer has the video thread in DXGI). After it, the `gprb net:` windows had 130-270 of 600 frames late, and the worst frame of each window came 134, 108, 99, 88, 80, 70, 58, 41, 30 ms late: about 1 ms less a second, to the end of the game (1.5-2 minutes). The rollbacks' cost went the same way (max 141 → 34 ms, where they cost ~5 ms before), and so did the age of the controller sample the frames used (max 113 → 22 ms against 13): a frame behind the throttle's schedule reads the controller at its due time (`CoreTimingManager::ScheduledHostTime`), so the input was that much older. "waiting for the GPU thread" went from 0.07 to 4 ms a frame, and the video thread's "presenting" from 0.00 to ~1 ms. Bug report #314's 2.5 minutes (KLON#304, NVIDIA) look the same.

**Cause.** The video thread fell behind the game in the stall, and it could only catch up at the difference between the screen's refresh and the game's 59.94 frames a second. A swap that the screen holds (a driver's VSync, or a compositor that shows one picture a refresh) takes a refresh, so pictures queued behind each other go out at the refresh rate: 0.06 pictures a second faster than the game on a 60 Hz screen, which is the 1 ms a second of the report. Meanwhile each rollback's load waited for the video thread to get through its backlog, the frames after it came late against their schedule, and their controller reads went to the past. The present hold is not the cause: capped at 8 ms after the due time, the harness's runs were as late as without the cap.

**Change.** `PresentStats::SkipBackloggedPresent`, at the start of `Presenter::Present`: a paced picture that the video thread comes to a field (16.68 ms) or more after the CPU thread made it (the copy's or end-of-render token's decision now carries its time), while a newer picture to show is already queued, is not drawn or swapped. A late picture is a repeated field on the screen either way, and skipped, the video thread is back with the game within a few pictures. The newest picture is always shown, nothing is drawn before the decision (so Vulkan does not keep an acquired image), and single core never skips (the decision and the present are on one thread). Each run of skipped pictures is logged, the first 50 of a process: "Present: the video thread was up to N ms behind the game; skipped M pictures to catch up". `PPR_PRESENT_BACKLOG_SKIP_MS=<ms>` sets the line (A/B; `0`: no skips, as before). `PPR_TEST_PRESENT_HZ=<hz>[,<queue>]` (tests) makes the swap act as a screen at that refresh with that many pictures queued (2).

**Measured.** `gprb_session.py` (D3D11, dual core, windowed, `long_haul`, delay 1, `chase` fights at damage ratio 0.5, 9,000 frames), scratch DolphinNoGUI linked against `build/lobby` (scripts and runs in `run/scratch/bug469`: `mkbuild.py` writes the scratch build's script, `run1.ps1` runs one match, `an.py` reads its logs). With `PPR_TEST_PRESENT_HZ=60` and video-thread stalls of 600-700 ms (`PPR_TEST_GPU_STALL=0.03,600,700,0,11`, the host only), before: after the first stall the host's worst frames per window came 103, 92, 80 ms late, rollbacks cost up to 113, 99, 95 ms, controller samples were up to 99, 86, 71 ms old (the report's pattern), 4,735 late frames in the match. With the skip (two runs): the window after each stall is back to 4-12 ms, the backlogs of 590-660 ms cleared in one run of 23-43 skipped pictures, 197 and 287 late frames. Without stalls or the test screen: no picture skipped (147 and 113 late frames). A slow GPU (14 ms of video thread a picture, no stalls): the host's late frames 4,653 → 3,544, controller samples up to 119-218 → 34-61 ms old, and it kept 59.9 frames a second (without the skip it ran at 54-57, the match 7,925 frames in the time of 9,195); its first 50 logged runs skipped 83 pictures in all. 0 desyncs and 0 checksum mismatches in every run.

**Not tested:** the reporter's PC and driver, a real 60 Hz screen with VSync forced in the driver, exclusive fullscreen, Vulkan / OpenGL / Metal, macOS / Linux / Steam Deck, the Qt Dolphin.exe.

**Skips pause when they do not catch up (bug report #482, 2026-12-05).** MAPL#779 (launcher 0.2.32, Windows 10, i5-9600K, GTX 1070, Direct3D 11 exclusive fullscreen, VSync off, 3x internal resolution, MSAA 8x): "massive stutters up to at least half a second at its worst but not noticing any drops in framerate ... it seems to happen most often whenever someone is hit", "only after new update". The game kept 59.9 frames a second while the video thread skipped runs of 17 and 19 pictures (415 and 223 ms behind, the second right after a KO), and 7 in a row when only 26 ms behind. A skip saves the swap, not the game's draws: a GPU that takes longer than a field to draw a picture (heavy effects at that resolution and MSAA) stays behind however many it skips, so the skip skipped every picture of such a stretch and the screen stood still. (The `gprb net:` present intervals of 0.2.32 counted skipped pictures as presents, so they show the video thread's own stalls, not these freezes; `OnPresent` now counts a skipped picture as skipped only, so `presents`, the intervals and the screen hitches are what the screen showed.) A first fix, 79386b5c6, never skipped two in a row (every other picture at worst); replaced the same day by this: after a skip, `SkipBackloggedPresent` measures how long the video thread takes to reach the next picture, and at half a field (8.34 ms) or more skips pause for 2 s (every picture shown, late, as before #469); the next backlog after that tries again. A held swap's backlog (#469) is reached at once after each skip, so it still clears in one run. The log line says when a run paused ("... skipped N pictures, then showed the rest late: a skip did not bring the next picture sooner (the GPU is slow to draw them)"). New test knob `PPR_TEST_GPU_DRAW=<ms>[,<on s>,<off s>]` (video thread, before the skip decision: a draw cost a skip does not save); A/B knob `PPR_PRESENT_SKIP_PAUSE=0` (never pause, as 0.2.32).

**Measured (#482).** `run/scratch/b482` (`run1.ps1`, `batch*.ps1`, `ab.py`; runs in `E:rawl-online-testingug482`), the #469 setup with a scratch DolphinNoGUI from `build/lobby`, one host-only condition per run, 9,000-10,700 frames each. A GPU slow to draw (`PPR_TEST_GPU_DRAW=22,1.5,3`: 22 ms a picture for 1.5 s of every 4.5 s, no VSync emulation), the host's longest gap between shown pictures per 10 s window: skips off (as 0.2.31) median 38 ms, max 66 ms; 0.2.32's rule median 334 ms, max 433 ms, 280 pictures skipped in runs of up to 14 (the report); the new rule median 62 ms, max 73 ms, 38 skipped, never two in a row (36 runs paused). The game ran at 55.6-56.2 frames a second in all three (the slow video thread holds the CPU thread up) with the same 1,610-1,670 late frames. The #469 condition (`PPR_TEST_PRESENT_HZ=60`, `PPR_TEST_GPU_STALL=0.03,600,700,0,11`): skips off 5,034 late frames, the frames after each stall about 100 ms late until the next (the #469 report); 0.2.32's rule 746; the new rule 781, each backlog cleared in one run (up to 40 skipped). 0 desyncs and 0 checksum mismatches in every run. Two runs of each kind failed in the menus (the harness timed out waiting for the CSS while this PC was also playing another game) and were run again. **Not tested:** a real GPU slow to draw (the knob sleeps on the video thread), VSync forced in a driver, Vulkan / OpenGL / Metal, macOS / Linux, the reporter's PC.

## Match traffic as voice for Wi-Fi and routers (2026-11-18)

In the harness's Wi-Fi model, busy channels made most of the waits for the peer. Wi-Fi (WMM) and
routers that queue by DSCP send voice first, so both session types mark their sockets' traffic as
voice (`Online::MatchQoS`): DSCP 46 with `IP_TOS` / `IPV6_TCLASS`, plus the voice service type on
macOS; on Windows, qWAVE's voice traffic type per destination, which goes out as DSCP 56 (CS7,
802.1p 7): without administrator rights a flow's DSCP cannot be set to 46 (`QOSSetOutgoingDSCPValue`
fails with access denied). A whole-machine session's sockets go
unmarked while they send a joiner's machine image or SD card, and a second after. Windows also turns
on Wi-Fi media streaming mode (no background scans) while a session's network is up.
`PPR_MATCH_QOS=0` turns it off. Checked on Linux (`MatchQoSTest`, and DSCP 46 on every datagram of
sessions through netsim). On Windows 11 (PR #64 review), the same qWAVE calls from a small program
(not Dolphin) to a receiver in WSL: no mark before the flow, DSCP 56 with it (IPv4 and IPv6), 0 while
set to best effort and after the handle closes, `IP_TOS` ignored, no change in `sendto`'s cost, and
`SetSocketMediaStreamingMode` returns S_OK at once even with no Wi-Fi connected; the four changed
files compile with MSVC (/W4 /WX). Not checked: a real Dolphin session on Windows, macOS at all, any
gain on a real Wi-Fi network.

**The mark goes off when the other player is not heard (bug report #578, 2026-12-10).** EVIL#996 and
CHAD#730 (Frontier, Los Angeles and Torrance, both Windows) each played others, but all 13 of their
Directs and room games on prod ended with "nothing from P2 in 20000 ms since the session began" on
Dolphin and the recomp alike, even though their matchmaking connect had worked both ways in about
80 ms, from the same ports. The connect's datagrams are unmarked and the session's are marked, so a
router or network that drops CS7 (network control's class) on the way in looks exactly like this. It
is not proven: in the same 3 days, four other pairs of Frontier Los Angeles players on Windows played
fine, and only one side's log came in. In mm's 3 days of room games, 13 of about 8,800 had the
signature (no game, no failed connect, back after ~20 s). Three were this pair's. Each of the other
ten pairs had played dozens of games together, so this pair is the only one that never connects. Now a gameplay session in which
a player has not been heard, or has answered none of our pings, 3 s in (`UNMARK_AFTER`) sends
unmarked for the rest of the session (`CheckMarking`, logged "3000 ms into the session, P2 (not
heard): our packets go unmarked ..."). A player is heard within a round trip, so a harmless mark is
lost only when the other session starts late. "heard" now logs how far into the session, and whether
we were unmarked by then. The 20 s line that gives up on a player now says what came from its address
(datagrams, pieces, the largest, answers to our pings), how many packets came from addresses no
player's and where the first came from, and whether our packets were marked. Test knob
`PPR_GPRB_TEST_DROP_MARKED=1`: nothing the session sends goes out while marked. Tested:
`test_direct_on_a_network_that_drops_marked_packets` (both games drop: both unmark at 3 s and hear
each other 3.04 s in; one drops: it hears the other but gets no pongs, so it unmarks; nothing
arrives: the new 20 s line). Whole-machine sessions (Other Games) are unchanged.

**A player whose datagrams come is not dropped for silence; the barrier's burst goes unmarked
(bug report #731, 2026-12-15).** The same two players as #336 and #574 (Linux host on a 4G router in
Australia, Windows joiner on a UK mobile network, 360-380 ms, both on the recomp with both fixes):
game 1 of a room played, then 10 of the next 13 games ended at the barrier "nothing from P2 for 7191 ms" with
nothing at all from the joiner, which had dropped the host 7.2 s after the host's (or its own)
barrier. In the 4 that started, the joiner took 2.6-4.7 s to get the host's barrier message (13
pieces) whole, where one round trip would do. Two changes:
- The session's silence check drops a player only when nothing at all came from it for the timeout,
  not when no message came whole: its pieces and pings show it is there. It logs once "no whole
  message from P<n> for <ms> ms, but <k> datagrams from it ...: still waiting on it", and "P<n>'s
  messages come whole again". The barrier and the joiner's wait for the host's setup still give up
  after 60 s.
- A state message over four small pieces (`BULK_STATE_SIZE`, in practice the host's at the
  barrier, over 1 Mbit/s) goes unmarked (`SetStateBulk`), as a whole-machine session's machine image
  does; the mark comes back when it is small again (not after `CheckMarking`). Likely, not proven:
  2-player matches that never started a game went from 7.4 % to 11.0 % for Linux hosts (DSCP 46)
  after the mark shipped (2026-11-19), 6.3 % to 5.8 % for Windows hosts, 10.8 % to 10.4 % for macOS.
Tested: netsim spikes take `min_size` (only datagrams that large are hit);
`test_a_player_whose_messages_come_whole_late_is_not_dropped` drops every datagram of 500 bytes or
more for 12 s from game 1's stage pick. Before: the joiner logs "nothing from P1 ... 138 of them
pieces ... unfinished: 1 of 13 pieces" and the host then the report's line; after: both wait and the
match runs.

**The mark also goes off after a long wait for the other player (bug report #770, 2026-12-16).**
LG#954 (Windows 10, wired, AT&T, a new account) never finished a game: every Unranked game, against
opponents on Dolphin and on the recomp who played everyone else, crawled through the countdown at a
few frames a second (waits of 0.3-5.6 s for the host's countdown buttons, GekkoNet's handshake 2 s
and 13 s where it takes about 0.3) until the player closed the window; a later try on the recomp also
ended within half a minute. The lobby's messages and pings came at once (the peer heard 40-80 ms into the session),
so `CheckMarking` kept the mark; the round trip went from about 100 ms at the connect to 1.4 s by the
barrier once the session's traffic grew. Other peer-to-peer games played fine on that line. A queue or
policer for CS7 that passes a trickle and holds back or drops the rest fits; it is not proven. Now a
wait of 0.5 s (`UNMARK_WAIT_MS`) for the countdown's buttons (`CountdownWait`) or for the match's
inputs (`RunFrame`'s wait on the peer) unmarks the session's packets for the rest of the session,
logged "waited 500 ms for the countdown's buttons for game frame N: our packets go unmarked ...".
Each side unmarks on its own wait, so both directions lose the mark. In 261 countdowns of 15 other
players' logs (bug reports #738-#768), 2 waits reached 0.5 s. A countdown wait of 0.5 s or more now
also logs the frames the agreed list and our own reach, and per player its own list's frame, its
longest silence, the datagrams both ways in the wait and the round trip, so the next report shows
which way the buttons stalled. Test knob `PPR_GPRB_TEST_DROP_MARKED=2`: marked packets are dropped
only from the countdown on. Tested: `test_direct_on_a_network_that_drops_marked_packets_from_the_countdown`
(both games pass the 3 s check, unmark on their first long countdown wait, and the match runs).

## Display lists are preprocessed once (2026-11-17)

**Why.** With the deterministic GPU thread (gameplay sessions, replays and spectating, whole-machine sessions) the CPU thread preprocesses every command before the GPU thread runs it, so that what the game can see of the GPU (PE tokens, draw done, the GPU's time) happens at the same emulated time on every machine. For a display list that is two jobs: copy the list into the aux FIFO (the GPU thread runs the copy, since guest memory can change before it gets there) and parse every command in it. A P+ pass that draws calls 611 display lists, 320 KiB (Final Destination, Mario and Marth), nearly all the same models and materials as the pass before; hidden re-run passes (above) call none. Before this change (main at 83fc6b35) this preprocessing was ~12% of the CPU thread at rollback distance 2 (perf, FD replay), about 170 us of every pass that draws, and every frame's shown pass draws.

**Change** (`VideoCommon/OpcodeDecoding.cpp`, `Fifo.cpp`). The preprocessor keeps a copy of each display list, by address and size, with the side effects its parse had, in order: CP writes (the vertex format), the BP writes `LoadBPRegPreprocess` acts on (EFB copy size, address and stride, draw done, the two PE tokens, the EFB copy trigger), indexed XF loads, and before each the cycles of the commands in between. When a list's bytes equal the copy (`memcmp`) and, if it has primitives, the vertex descriptor and the VATs they use equal those it was parsed under, it is not parsed again: its effects are replayed in order (a BP write gets the same cycle count it got in the parse; an indexed load reads memory now, as a parse would), the remaining cycles are added, and the aux FIFO gets a 16-byte header pointing at the cached copy, which the GPU thread runs instead of a fresh copy. A list with an unknown opcode is not cached; one whose bytes or format change more than 4 times is preprocessed as before. Replaced copies are freed in `SyncGPU` once the aux FIFO is empty (no header can point at them any more). When the cache holds more than 32 MiB, the next list empties it and its copies are retired the same way: emptying it in `SyncGPU` itself could free the copy and slot of the list being preprocessed, since `PushFifoAuxBuffer` runs `SyncGPU` when the aux FIFO is full (PR #61 review). The aux FIFO is in no savestate or rollback snapshot. `PPR_DL_CACHE=0` turns the cache off (A/B).

**Hits.** FD replay: 96.2% of display list calls (1,144 lists, ~480 KB cached; 3.7% from 31 lists that change); whole-machine vanilla Brawl match: 98.8% (4,055 lists, ~870 KB); Tatsunoko vs. Capcom's attract mode: 99.1% (113 lists, 10.7 KB).

**Speed** (one binary, `PPR_DL_CACHE=0` against the default, interleaved rounds, Null video; `gprb_mispredict.py` FD recording). Frame cost:

| | frame | shown pass | re-run pass | FIFO events per drawn pass |
|---|---|---|---|---|
| no rollback (4 rounds) | −4.7% (4/4, −7.5 to −1.5%) | same | | 171 → 135 us |
| distance 2 (6 rounds) | −3.0% (5/6) | −3.1% | −2.9% | shown 171 → 138, re-run 195 → 154 us |
| distance 7 (4 rounds) | −1.3% (4/4) | −2.5% | −0.9% | (only 2 of 7 passes draw) |

Whole-machine vanilla Brawl (sync test at distance 6, a closed-loop match against a level 3 CPU, 3 rounds): FIFO events per re-run frame 0.187-0.189 → 0.159-0.162 ms in every round; re-run frame −1.8%, +3.2%, −2.5% (each run is a different match: about ±3% spread). Tatsunoko vs. Capcom: no change (0.41-0.43 ms a re-run frame either way). At distance 7 the frame profile times events in one pass of 7 (`EVENT_SAMPLE_EVERY`), always the same position, so compare whole passes there.

**Checks.**
- The GPU thread gets the same bytes: a running hash of every display list it ran and every indexed XF load it popped, cache off against on, was identical on the FD replay (1,713 checkpoints of 1,024 lists) and a ranked game on stage 45 (14,261 checkpoints), and during development on the FD replay at distances 2 and 7 and 6 ranked games on 6 stages (~88M display lists in all).
- The game sees the same thing: every FD replay run above equals the reference trace frame by frame (RNG, fighters); 34 ranked games recorded on 0.1.136 by players without the cache (all 42 characters, the 9 stages in the sample) played back with every checksum equal, 372,965 frames; whole-machine sync tests (every RAM byte checked every frame) on vanilla Brawl (11 matches) and Tatsunoko vs. Capcom: 0 desyncs.
- Not checked: Windows/MSVC and macOS builds, a two-machine session (the ranked replays come from machines without the cache), a picture comparison on a real video backend (the GPU thread's input is the same bytes).
## Presses during a hitch and after a long rollback (GitHub issue #53, 2026-11-20)

**Report.** AlephZeroChill built a harness that plays human-like presses at any instant of the host clock (not on the game's reads) through a real two-instance session and checks every frame against them (`tools/input_fidelity.py`, `ppharness/inputtape.py`, `ppharness/inputoracle.py`, harness `pad_tape`, `PPR_GPRB_INPUT_TRACE`), and found two ways a press could be lost or moved by a frame:

1. After a hitch longer than a field (a shader compile, the OS, the disk) or a rollback that ran past the next frame's due time, the throttle runs the frames it owes back to back, and every read more than a field behind (`HostPadFarLate`, Phase 32's slow-PC rule) took the controller as it was then. The catch-up frames got about the same sample each, so a press made during the hitch was skipped and holds came out frames too long or short. With a controller that keeps a history (the Wii U adapter), the first frame back within a field read its due instant from the past, earlier than the frame before it: the input went backwards (a press seen, then not, then seen again).
2. The read after a rollback (`HostDecodeReadAt`, see "Held buttons ... after a rollback") waited for all the re-runs, so a pad mapped in Dolphin (no history) was read up to the rest of the re-runs late (up to ~12 ms); and with a history, a read less than 1 ms late (a fifth of them, 0.36 ms on average) took the controller then, so a press or release in that sliver went into the frame before its own.

**Change** (their patches, `ef6c29b5d`, and a commit after it). `ReadHostPad`: a read more than a field behind takes its due instant from the history (`catchup`) for up to `HOST_PAD_FAR_STREAK` (24) such reads in a row; a channel still that far behind after them is a PC that cannot keep full speed and reads now as before (`PPR_GPRB_PAD_CATCH_UP=0`: never). No read outside a re-run stands for an earlier state than the channel's newest (`held`, `PPR_GPRB_PAD_MONOTONIC=0`: off). `HostDecodeReadAt` takes the history whenever it comes behind its due instant, and the session takes the read in the first re-run pass at or after that instant instead of after the last one (`DeferredReadDueInRerun`, `PPR_GPRB_DEFERRED_READ_DUE=0`: neither). In a re-run pass guest memory is an earlier frame's, so there the read's decode takes P+'s light presses and START hold as the frame's loop top read had them (`s_decode_ctx`). A mapped pad still has no past: nothing can bring back a press made during a hitch with one. Telemetry: `catching up N, held N` in the `gprb net:` pad reads.

**Measured** (`input_fidelity.py` on Windows, two DolphinNoGUI in one PC through netsim `r114j1` = 57 ms each way, dual core, Null video, 90 s of tape, fixes on and off in one build by the variables above, the same tape seeds in both arms; other sessions' Dolphins shared the PC). The player whose machine hitches (`PPR_GPRB_TEST_HITCH=300:60` on B, a controller with a past), 2 runs each:

| | presses held > a frame never seen | holds a frame too long / short | input went back | reads one field apart | reads > 1.5 ms off their grid |
|---|---|---|---|---|---|
| off | 5, 4 | 22, 21 | 0, 3 | 98.70, 98.75% | 0.97, 0.91% |
| on | 0, 0 | 0, 0 | 0, 0 | 99.98, 100% | 0, 0% |

A mapped pad (`--model mapped`, delay 2, no hitch, 2 runs x 2 players): reads more than 1.5 ms off their grid 3.3-4.2% -> 0.3-0.7% (p99 3.7-4.1 -> 1.1-1.3 ms), holds a frame off 73 -> 39 in all; with B hitching, B 46 -> 28 and 5 -> 3 presses unseen (no past to catch up from), A 32 -> 10. No hitch, a controller with a past: holds off 2 -> 0. A slow PC (B's every pass +14 ms, `PPR_GPRB_TEST_FRAME_COST_US`): B reads far behind on every frame in both arms and never catches up (the streak), as before. Latency from a press to the own screen at delay 2: median +0.2-0.6 ms with the fix in all six comparisons (the late reads after a rollback were a little fresher than their frame), p99 the same, the other screen the same. 15 runs, 83,798 confirmed checksums compared, 0 mismatches, 0 desyncs. `test_diag_bug70.py` rtt130: 99.68% of frames one sample after the last.

**Tests.** `HostPadReadTest`: ReadsFarBehindScheduleTakeTheControllerNow (24 catch-up reads, then now), TapeIsTheStateAtEachInstantAsTheDeviceShowsIt (theirs), new TheReadAfterARollbackJustPastItsDueTakesTheDueInstant (fails with `PPR_GPRB_DEFERRED_READ_DUE=0`); `test_inputoracle.py` (11, no Dolphin); `test_input_fidelity.py` (two instances: lan, r114j1, r114j1 with a hitch; mapped informative). **Not tested:** a real Wii U adapter or a mapped controller, a real hitch (shader compile) rather than a sleep, a real slow PC, macOS / Linux in this tree (their runs were Linux), the Qt Dolphin.exe, 3-4 players.

## A Wii controller is read at the loop top, as a GameCube controller (2026-11-30)

2026-11-30, after the input review: the Wii Remote, Classic Controller and Nunchuk next, and what makes them hard.

**What was wrong.** Phase 34 gave a Wii controller a GameCube controller's latency, not its timing. The frame's input was still the pad the game's pad thread made in its pass, and when that pass's sample was taken was not ours to say: Dolphin builds an emulated Wii Remote's state at each update of the emulated Bluetooth adapter (200 times a second of emulated time), and the game's KPAD and gfPadSystem make the pad of the newest report. Against the frames (59.94 a second) the reports drift, so a frame took the same sample again or skipped one; on a frame with a rollback the report was built during the re-runs, a few ms before the pass, and on a frame without one before the throttle's sleep, about a field before it. `harness/tests/test_diag_wii_counter.py` (the harness's `wiimote_input` got a `counter`, as `pad_counter`: buttons that count fields of the host clock, so the replay says which sample each frame ran with), Unranked, 60 s, the share of frames that took the next sample: a Classic Controller 68-70% on loopback and 45%, 65% and 91% in three runs through netsim at 57 ms each way; a Wii Remote alone 71% and 94%; a GameCube controller 99.8% (`test_diag_bug70.py`).

**What is hard about them.** A GameCube controller is one read with no state: the SI's poll, which `ReadHostPad` puts on the throttle's schedule, and whose result the host makes into the game's pad itself (Phase 33). A Wii Remote is not read by the game at all: it is a stream of reports through an emulated Bluetooth stack, the state behind a report is stateful in Dolphin (`BuildDesiredWiimoteState` steps the motion simulation each call, so it cannot be asked at any other time), and the pad is the game's own library's work on it (calibration, KPAD's clamps, gfPadSystem's scaling and button layout per extension), which Phase 34 took for something the host cannot redo.

**Change.** The host redoes the part that is the player's hands: buttons, sticks and triggers.
- `WiimoteEmu::Wiimote::ReadPadControls` (and `Nunchuk::ReadStickAndButtons`): the controls as the next report would carry them, with nothing stepped. `Gprb::WiiSource` (`Core/Rollback/WiiPadSource.cpp`) reads that for an emulated Wii Remote (a mapped controller or keyboard; a real Wii Remote passed through has no such state and plays as before), and keeps its past: a thread samples it 1,000 times a second into 512 samples, as the input suggestions' sampler does a mapped GameCube controller (`PPR_GPRB_WII_PAST=0`: none).
- `Gprb::WiiDecodePadSlot` (core, `GameplayRollback.cpp`): that read made into the pad's bytes. The arithmetic was fitted to sweeps of the game (`test_diag_wii_sweep.py`: every button, all 4,096 + 1,024 positions of a Classic Controller's sticks, its 32 trigger values, 7,569 positions of a Nunchuk's stick; 0 differ): a Classic Controller's stick axis is (raw - centre) x 16 or 32, nothing inside 60, everything from 308, the pair held inside the unit circle, times 100 towards zero; its triggers raw x 8, 30 to 180 onto 0 to 255; a Nunchuk's stick is held inside a circle of 127 and each axis is (|v| / 100, at most 1) to the power 1.2, times 100. The button words per type are InputView.h's. The buttons go to +0 and +4, the sticks to +0x30..+0x33, the triggers to +0x34 and +0x35; the rest of the pad stays the newest pass's (the accelerometers: a shake is as old as before).
- The pad's third button word (+8) is the buttons the pad had before the pass. In a session that is whatever the session wrote into the pad last (the frame's input when the player's port has the Wii Remote's number, "no controller" otherwise), so the pass's is not the controller's: the decode writes the buttons of its own read for the frame before, as the game does offline.
- The session (`CaptureLocalInputs`): a Wii player's local input is `WiiHostDecodeRead` at the loop top, read as `ReadHostPad` reads a GameCube controller (now when the loop top is on time, from the past at the loop top's due time when it comes over 1 ms behind, also for the frames catching up after a hitch; never older than the last read). Early input (Phase 34) is off then and GekkoNet has the whole delay; the read after a rollback's re-runs is the deferred one (`WiiHostDecodeReadAt`), as a GameCube controller's.
- A check that runs in every match: each pass made while the controls stood still for four passes is compared with the decode (`passes checked`, `differed` in `gprb input: Wii controller decoded on the host: ...`, every 600 frames). One that differs logs the bytes, and the pass is the input again (with the whole delay: a frame later than Phase 34's early input, while it lasts) until 30 checked passes in a row agree; after ten such times, for the rest of the session. `PPR_GPRB_WII_DECODE=0`: never decoded (Phase 34's early input as before).

**Results** (this PC, other agents' tests running at times; same build with the decode off for the first row):

| 60 s of Unranked, frames that took the next sample | loopback, delay 1 | 57 ms each way, delay 2 |
|---|---|---|
| Classic Controller, decode off | 68.5% | 45%, 65%, 91% (earlier build) |
| Wii Remote alone, decode off | 70.5% | 94.5% |
| Classic Controller, decoded | 99.1%, 99.2% | 98.7%, 97.9% |
| Wii Remote alone, decoded | 99.1%, 99.0%, 97.9% | 95.3% (no past yet, 187 late frames), 98.9%, 97.2% |
| GameCube controller (`test_diag_bug70.py`, this build) | 99.9% | 99.8% |

What is left is the test's own edge: the counter steps at the frames' rate, so while a read's instant sits within its jitter of a step it takes both sides (the misses come in bursts of a few seconds), and a frame GekkoNet holds back for time sync skips one. Read to use is unchanged (median 16.7 ms at delay 1, 28-33 ms at delay 2; early input: 15.9-16.2 and 30.9).

- `test_online_wii_decode.py` (new): in an Unranked match every button of each controller type (PLUS too) and the stick directions are held for 12 frames; the decode was in use on all 600 frames of a window, 482 / 542 / 506 passes checked (Classic / Wii Remote / Nunchuk), 0 differed, and each button's word and stick value is in the replay's frames. Both cases of the +8 word ran (a match where the pass's followed the controller and one where it stayed 0).
- `test_diag_wii_bad_link.py` (a Wii Remote player and a Nunchuk player pressing at random for a minute, 60 ms each way, 8 ms jitter, 2% loss): 3,720 checksums compared, 0 mismatches; 361-445 passes checked per 600 frames, 0 differed.
- `test_online_wii_remote.py` (Classic Controller; Wii Remote + Nunchuk: lock-in, movement, quit hint, the game's quit buttons, the replay played back in step): passes. Its first run lost the harness connection to one Dolphin while it booted (before any match); the rerun passed.
- Unit tests: `WiiPadDecodeTest` (81 points of each stick, all triggers, all 38 buttons, from the sweeps), `HostPadReadTest`, `InputSuggestTest` pass. The whole `tests.exe` has three failures in files this does not touch (`IniFileTest.ConcurrentSavesWriteOneWholeFile`, `PatchAllowlist.VerifyHashes`, `PageTableHostMappingTest.MemChecks`), not compared with a build without the change.

**Not done / not tested.** A real Wii Remote (Bluetooth passthrough or Dolphin's "real Wii Remote"): no host state to read, plays as before. EmissaryRecomp: `Gprb::WiiSource` there returns nothing (core/compat), so its Wii controllers play as before: the game thread samples SDL's Wii driver at the retrace into its KPAD stand-in, which is on the frame's schedule already (no 200 Hz report stream), but has no past for a late frame and no harness Wii Remote to measure with. Motion (a shake) stays the pass's. Players whose mapping uses a mouse's motion for a stick (the decode's reads share the Bluetooth adapter's input channel). macOS / Linux builds. A Nunchuk's stick was swept at every third value only.

## P2's entrance hotkeys: the holds kept to game frame 140 (bug report #486, 2026-12-05)

**Report.** SOSA#808, launcher 0.2.32, ranked, GameCube controller: "i cant change to ice mode at start of game during ranked". Their log has five Samus games where they held D-pad right through the load (`at the barrier (P2 ..., holding 0x0002`, both machines `countdown buttons 0x0000 0x0002 0x0000 0x0000`), always as P2.

**Cause.** Phase 27 was verified only with the holder in P1. The fighters enter one after another, and in a 1v1 P2's entry reads its hotkeys at about game frame 117-124: offline (P+ v3.2.1, Samus vs Samus on Final Destination, P2 holding D-pad right only in a window of game frames) 0-60, 61-100 and 101-116 gave fire, 61-140, 101-120 and 117-124 ice. In a 4-player game P4's entry reads them before frame 120 (0-120 ice, 121-215 fire). Online, the countdown gives each port its hold only up to game frame 119; from `start_frame` (120) each port has its player's GekkoNet input, and the first frames of it (the input delay's, which nobody sent) are neutral. So P2 never got ice mode online, and holding the button on past the countdown did not help either (held to session frame 87: fire). Harness on the 12-04 build, P2 holding: fire on both machines; P1 holding: ice. Offline with P+'s netplay codes (NETPLAY.GCT) P2 gets ice, so the codes are not the cause.

**Change** (`GameplaySession.cpp`, `HoldsAfterCountdown`): every port's hold is ORed into its player's input (gfPadStatus +0x0 and +0x4, as `CountdownSlots`) up to game frame 140 (`HOLDS_AFTER_UNTIL`), well before GO (game frame 214 in a 1v1), so no taunt comes out of it; whatever the player presses meanwhile still counts. Every machine does this to the inputs GekkoNet gives it, so the replay and the spectate stream record the result and play it back on any build. Mixed builds: each player's state sends `hold_after` with its hold, and the host sends `holds_until` (140, or none) with the holds only when every player still in the session sent it; a joiner takes the host's value (at most 180). An older build anywhere in the session keeps the countdown's end, as before, so neither the setup hash nor `NETCODE_VERSION` changes. The log line says so: `gprb: countdown buttons ..., kept until game frame 140`.

**Verification** (scratch DolphinNoGUI `run/bin/b486`: HEAD's objects from `dolphin/build/lobby` with this `GameplaySession.cpp`; base `run/bin/b486-base`):
- `harness/tests/test_online_start_hotkeys.py`, now parametrized by the holder's port (the holder is picked by port after connecting, not by who searched first): P1 holding, 0 mismatches on 376 confirmed frames, replay played with no checksum mismatch (740 frames); P2 holding, 0 mismatches on 379, replay 752 frames. P2's smash is ice and P1's fire on both screens and in the replay (`run/artifacts/game-bridge/start-hotkeys-p2/`, `run/artifacts/replays/start-hotkeys-p2/`).
- Mixed builds, P2 holding: base build as either player, no `kept until` on either machine (P2 fire, as before), 0 mismatches on 378 and 390 confirmed frames.

## Entrance hotkeys pressed during the countdown (bug report #696, 2026-12-14)

**Report.** ZAH#200, launcher 0.2.48, Windows 10: Samus never started in ice mode at the start of Unranked games. Their four Unranked Samus games (all as P2) logged `at the barrier (P2 ..., holding 0x0000`; their one Ranked Samus game that evening, a set's game 2 entered from the character select, logged `holding 0x0002` and `countdown buttons 0x0000 0x0002 0x0000 0x0000, kept until game frame 140`.

**Cause.** Online, the countdown took only the buttons held when the match appeared (Phase 27). In Unranked that moment comes without warning: game 1 loads straight from the waiting room when the search finds someone (the match was on screen 1.6 s later), and later games load the moment the opponent locks in (they had waited 8 s on the character select, where the D-pad is quick chat's). Offline the entrance reads the hotkey well after the match appears. Measured offline (P+ v3.2.1, Samus on Final Destination, harness frame stepping from a savestate, D-pad right held on one game frame only, her ice colour read from her fighter's memory): each entrance reads it on exactly one game frame, 28 after it enters: 30, 60, 90 and 120 for P1-P4 of a 4-player game, 30 and 120 for a 1v1's P1 and P2. The countdown's "3" shows from about frame 40, "2" from about 95, "1" from about 155, GO at 214. So offline a 1v1's P2 can press the side taunt as late as the "2" and still get ice mode; online nothing pressed after the match appeared counted, for any port. `start_frame` cannot move below the loads (the 4-player reads at 60 and 90 are before them, Phase 21), so the countdown has to take the input itself.

**Change** (`GameplaySession.cpp`, "Countdown input"):
- Every machine samples its player's digital buttons (as `SampleHold`) at each countdown frame for the frame `cd_ahead` later and sends its samples to everyone (`"t":"cd"` control messages, runs of equal values from `cd_from`, each message carrying all of them so a lost one is replaced). `cd_ahead` is the slowest round trip at the barrier in frames plus 2 (3-30; 150 ms when unknown); `cd_from` is `cd_ahead` + 3.
- The host fixes every port's buttons of a frame once it has every player's (a player who left: what it sent, then none) and sends that list in its own messages. Every machine runs a countdown frame only with the host's buttons for it, waiting on the host when they are late (`CountdownWait`, logged when it takes 50 ms or more; 10 s without them ends the game; an emulation pause or stop skips the pass and waits again on the next, as at the barriers). A port's countdown buttons are its barrier hold ORed with these, so holding through the load works as before.
- The last countdown frame's buttons are kept into the match up to game frame 140 with the holds (`CountdownInputAfter`, applied to each pass's input before it runs and is recorded): a 1v1's P2 reads at frame 120, the session's first, whose input is the input delay's.
- Mixed builds: each player's state says `cdl`, and the host turns this on (`cd_ahead` with the holds) only when every player's does and keeps the holds after the countdown. Otherwise the countdown is as before; the setup hash and `NETCODE_VERSION` do not change.
- Replays: `BeginReplay` moved from the barrier to the start barrier, where the countdown's buttons are all known; `SETP` has them as `cd` (`from`, and runs per port). `SIM_VERSION` 5 for a game where any was pressed (older builds refuse it, with "Play anyway"); a game where nobody pressed any is still written as 4. Playback runs the countdown with them.
- Log lines: `countdown buttons ..., kept until game frame 140, live from game frame N (M frames ahead)`, and at the start barrier `countdown input: P1 0x0002@40 0x0000@152, P2 none (waited ...)`.

**For players.** The side taunt now counts from the stage select (held through the load) or pressed once the match is on screen, as offline, up to a few frames (the round trip) before the entrance reads it: in a 1v1, P1's entrance reads it about half a second in, before the "3" shows (so P1 still has to be holding by then, offline too), P2's during the "2".

**Verification.** `harness/tests/test_online_start_hotkeys.py::test_samus_starts_in_ice_mode_online`: a Direct 1v1, Samus against Samus, the side taunt held by P1 or P2 either from the stage select through the load (`load`) or only during the countdown (`countdown`: pressed once the session is in its countdown, at game frame 10 for P1 and 60 for P2, let go at 150). Each case checks the countdown input logged on both machines, the holder's Samus in her ice colour and the other in fire on both machines, a forward smash each, 0 confirmed-checksum mismatches, and the replay played back without a desync. All four cases passed with `run/bin/b696` (a private NoGUI build of this tree): P1 countdown (pressed at game frame 18, `P1 0x0002@24`, 511 frames compared), P2 countdown (pressed at 63, `P2 0x0002@68`), P1 load and P2 load (`0x0002@6`). The first build of this ended a session when the harness paused the emulation to read memory mid-countdown (`waited 4.9 ms and never came`); a pause now skips the pass. Not tested: 3-4 players, a real network's round trip, a game with an older build on one side (the fallback), EmissaryRecomp (it gets this with its next core build).

## The last-stock song no longer goes silent (bug report #505, 2026-12-08)

**Report.** ION#370, launcher 0.2.34: the music sometimes stops when it changes mid-match (the last stock, or Yoshi's Island's seasons, as the player remembered it). Their log's only mid-match change: Wario Land, P2 down to the last stock at game frame 6203 (`notifyEventDead _nSleepFrame[1] = 6203`), `SDStreamOpen (slot:1): .../Super Mario/Battle With Wario_b.brstm` 35 ms later, in a session with a rollback on 43% of frames.

**Cause.** P+'s Custom Sound Engine (`CSE.asm`, the scMelee process hook at 0x806D2164) switches a song that has a `<song>_b.brstm` once one of the last two players is down to one stock, or once the timer passes the song's switch time (TLST +0xC): it sets its pinch flag (0x8053EFC0), stops the song (`sndSystem::stopBGM`, 18 frames) and has the stage song object (`*0x805A01D8`, in the Sound heap) start the same id again one frame later, which opens the `_b` file. The flag, sndSystem and the song object are all outside the region set, so a rollback does not undo the switch and a re-run does not start the song again: the start happens once, in whichever pass comes next. The sound bookkeeping (Phase 6) took the song started in a frame's first run and not in its re-run for a mispredicted sound and faded it out; the old song was already stopped, and nothing started either again. The stock P+ card has six such songs (Battle with Wario, Overworld [SMB] and [SMB2], Vs. Knuckles, Spread Justice, Like a Snake). Whether it hit depended on the pass the start fell in: a rollback reaching back over it.

**Change** (`GameplaySession.cpp`). Streams (the sound archive player's stream instances, `SND_STRM_MANAGER` +0x60: Brawl streams only its music) are marked when they start (`SndEntry::stream`, `SoundIsStream`) and are never stopped as mispredicted; a re-run that starts the same song while it plays is still re-attached to it. A replay seek no longer stops them either (`AllocatedSounds` leaves them out): the song object is not in the keyframes, so a seek back over the stage's song or a switch left the match silent the same way.

**Verification.** `harness/tests/test_music_switch_rollback.py`: a sync test (distance 3, bookkeeping on) on Battlefield with a one-song tracklist of Battle with Wario, P+'s switch triggered six times (the switch time set to 0xFFFF, the pinch flag cleared), a song stream must be allocated 150 frames after each. Before (`run/bin/eg`): 4 of 6 switches silent (4 sounds stopped); an earlier scratch series 2 of 5 matches silent. After (`run/bin/b505`, a private NoGUI build of the tree): 3 runs, 18 of 18 switches with music, `_b` opened each time, 0 desyncs. Not tested: a network session, listening, Yoshi's Island (no `_b` song on its tracklist on the stock card; the reporter's seasons may be another stage's switch or the same one).

## The Hammer's and the Star's tune, and the song after them (bug report #967, 2026-12-22)

**Report.** BLUE#580, launcher 0.2.64, an online 4-player vBrawl game with items: no music from the Super Star, the Hammer and the Golden Hammer, and the stage's music stays off for the rest of the match after a Golden Hammer.

**Cause.** These tunes are sequence sounds (`snd_seq_item_Hammer` 0x2072, `_Goldenhammer` 0x2073, `_Superstar` 0x2074) that `sndSystem::playSE` (0x800742B0) counts: an entry of sndSystem's handle table (+0x2D4, 32 of 0x20 bytes) keeps the tune's serial, id, kind (+0x10: 2, and 1 for the Final Smash songs `snd_bgm_seq_*` 0x1B49-0x1B4C) and users (+0x1C). A tune that plays already is not started again, it gets one user more; the stop by serial (0x80075FAC) takes one off, and only the last one stops the sound and gives the stage song its share of the volume back (+0x704: 0.2 under a kind 2 tune). The current tune is at +0xBAC (kind) and +0xBB0 (serial), those it interrupted at +0xBB4 (6 serials). The fighter keeps the serial in a work variable, which is in the region set; sndSystem is not. So a re-run of the frame where a hammer was picked up found the tune playing and only added a user: the sound bookkeeping saw a start the re-run did not repeat and faded the tune out as mispredicted, and the one stop at the hammer's end left users over, with the song at 20 % for the rest of the match.

**Change** (`GameplaySession.cpp`, `ReadTunes`, `RestoreTunes`, `SettleTunes`). What sndSystem knows about the tunes (the entries but their handles, the share, the current tune and the interrupted ones) is read before each frame runs and put back before a re-run's first frame. The re-run starts and stops the tunes as the first run did, and the bookkeeping matches their sounds as any other's. Entries of other sounds are left alone. Two things the restore cannot undo are set right at the loop top once the newest frame has run again: the song's volume, when it is not on its way to the one the state asks for (45 frames, sndSystem's own fade), and a current tune that a run which was undone had stopped, which is started again. Replay keyframes keep the same state, so a seek puts it back too, and stops a tune that is another than the keyframe's (`StopOtherTunes`: it can have the same sound object and id). No change to the region set, the wire or the replay format; EmissaryRecomp gets it with its next core.

**Verification.** vBrawl V4 on one instance, a recorded match with one item on, played again with every frame rolled back 3 frames and mispredicted inputs. Before (`run/bin/b961`): the tune silent within a few frames of the pickup, 3 to 7 users for one or two players, the song down until they ran out. After (`run/bin/b967`): in two hammer matches and one Star match the tune, its users (1 or 2) and the song's volume (0.2, then 1.0) as in the recording without rollbacks. The restart, which no such run needed, was forced by writing sndSystem's state as after a tune's last stop mid-match: in the 3 of 6 times a rollback undid it, the tune was started again and the song was down. `harness/tests/test_item_tune_rollback.py` (P+, a sync test at distance 3, hammers only) fails before (3 users, no sound) and passes after; `test_music_switch_rollback.py` and `test_replay.py`'s Direct game with its seeks pass. Replay seeks into and out of a hammer's tune: before, the song stayed at 0.2 and no tune played from the first seek back on; after, 9 of 10 seeks as in the straight playthrough (the tenth was sampled just as the tune ended), also from one tune to another and out of it again, with no desync. Not tested: the Golden Hammer's own tune (none spawned in the test matches; the same code with another id), the Final Smash songs, a network session with rollbacks (the Direct game with hammers had none on localhost), listening, EmissaryRecomp.

## The match's memory starts the same on every machine (Brawl Minus, 2026-12-25)

**Report.** Nine Brawl Minus games of 429 desynced in its first three days, in every mix of Dolphin and EmissaryRecomp, some without a single rollback. Playback of the replays went with one of the two players each time, and nine clean games played back with every checksum equal.

**Cause of two of them.** Brawl fills its heaps with 0xCC at boot only: a freed block keeps its bytes, and the next object made there starts with them where its constructor writes nothing. Those bytes depend on what each machine played before. The game's own code does not read them, but a mod's script can: Dr. Mario's pill tests a variable past the end of its article's array (`docs/design/brawl-minus.md` §5). (The other seven were one of the mod's codes, same section.)

**Change.** `OnStageCreate` (the stage's constructor, live and in playback) fills the free blocks of the match's nine object heaps (`Fighter1Instance` to `Fighter4Instance`, `FighterTechqniq`, `ItemInstance`, `StageInstance`, `Physics`, `InfoInstance`) with 0xCC: `FillFreeMatchMemory`. The heaps are made for the match by then and the fighters are not. Blocks in use and every block's header are left alone, and a heap whose block list does not add up is skipped. 5 MB, of which 1.7 to 2.1 MB held leftovers even in a fresh playback Dolphin, in about 1 ms; the log says `match memory cleared: 9 heaps, ...`. 0xCC is what a fresh boot has, so earlier replays play as before. The resource heaps are not filled: files are loaded over them.

**Checked.** With 1.3 MB of leftovers written into the fighters' heaps before the stage, the build before plays both Dr. Mario games as the player who was wrong did, checksum for checksum, and the new one as the player who was right. The nine clean games still match, alone and after another match in the same Dolphin. Against a player on an older build nothing gets worse: that player's memory has its leftovers, as before.

**The fighters' variables (REX, 2026-12-25).** The same, outside every heap. P+'s "LA Variables Expansion" keeps the script variables of a port's fighters in a record of 0x880 bytes at `0x935F0000 + port * 0x880`, three parts of 0x2D4 bytes, and a new fighter resets its own part alone. In a match without partners the other two parts are never written, and no game clears them. A script with a variable number past its fighter's (100 ints, 74 floats, 128 flags) reads and writes there. REX's Zero sets flag 993 with his third side special, nothing takes it back, and his landing after a special fall plays four times as fast while it is set: after one such game he landed that way for as long as Brawl was open, and in the next match against someone else the two machines disagreed at his first such landing. Of 69 REX desyncs of that kind, all 61 with Zero play as the one player with the flag clear and as the other with it set, checksum for checksum. Shadow's landing reads flag 600, which nothing sets. Dozens of REX's fighters use such numbers, and a few of P+'s (Lucas, Lucario, Knuckles, Dedede). Of the 123 other REX desyncs, 45 play as either player depending on what those records hold (Metal Sonic, Shadow, Bayonetta, Bandana Dee, Phantom Ganon).

`FillFreeMatchMemory` zeroes the four records too (as at boot), where the build has P+'s code: the hook at `0x80585540` leads to code that loads `0x935F0000`. The log's line ends with how many bytes were left over. `test_replay.py` plays with the records full of junk. On that build, all 106 of these games play as the player whose records were clear, and of 120 clean REX games 118 still match. One of the two others desyncs on the build before as well. The other is the price of the fix: both players had the same leftovers, so their game never desynced, and its replay plays differently with the records clear.

Project+ itself has it too: of 199 Project+ desyncs played with those records changed, 13 flip checksum for checksum, all with Lucas (his down special, status 0x115, in the seven looked at).

**Open: a hit that depends on the match before.** Two REX replays (f98feb69, 31751750) and one Project+ replay (b862fd28) play as either player from run to run in one Dolphin, with nothing written. In f98feb69 an attack that overlaps with two hitboxes does 4% or 8%; the result depends only on how many matches that Dolphin played before (the 1st, 2nd and 8th one way, the 3rd to 7th the other, five Dolphins out of five). Not the cause: the collision pools (`0x80661660`, 500 + 800 nodes in the System heap, never put back in order), the collision nodes' ids (`0x80B84E70`), the attack ids (`0x80B87930`), `0x8059C428`, `0x8059C66C`. Rare: 1 of 199 Project+ desyncs played three times each.

**Finding such a bug.** The desync's checksum can be solved for what the wrong machine had: it is a CRC of the frame, the three random states and the fighters' fields, so with the right machine's values from playback, each guess (one field, or a number of draws) is checked exactly.

## Corrections the game cannot see (GitHub PR #113 by kalomaze, 2027-01-01)

An input that arrives late and is not the predicted one was always a rollback. Often the game reads both the same: a stick that moved inside its dead zone or past its full tilt, a resting C-stick, a trigger that is not Shield. Such frames are kept now (`InputEquivalence.cpp`, `ShortenRollback` in `GameplaySession.cpp`): the longest run of them at the start of a correction is not played again, and if that is all of it there is no rollback. Nothing goes over the network for it, so a game with it plays against one without. The replay gets the real inputs.

**When two pads are the same.** Buttons, errors and the controller's kind are equal byte for byte, and:

- main stick: the same after the game's cap to a circle of 100, where up to 27 is nothing and from 97 on is full;
- C-stick: both inside 50 from the centre and 42 on each axis, at most 25 upwards, and on the same side in height (it also feeds automatic smash DI);
- L and R: on the same side of 45 if bound to Shield, any depth if not.

**Its limits.**

- **Project+, Cobalt and REX 0.5 only** (`TestedBuild`). Combo Mode, R+, Raturdays, Brawl Minus, P+Ex and vBrawl roll back for every difference, as before. R+ and Raturdays have REX's folder, so REX goes by its key's hashes: a new REX has to be added there. vBrawl and Minus read the main stick otherwise, and desynced within seconds when they were tried with these rules.
- **Only with the input code that was checked**, found in the game's memory by CRC every frame, each of the three readers for itself. A Project+ or Cobalt release that changes one turns that part off without a word: `resimulations_skipped` in `gprb_status` then stays lower, or 0.
- **GameCube controllers only** (anything that reaches the game as one). A Wii Remote, Nunchuk or Classic Controller counts as different whenever a byte differs.
- Off for the rest of a match once a player has left it, and in sync tests and frame dumps.
- A move script or code of a mod that reads the raw stick itself would not be covered. None was met in the games below.
- `PPR_GPRB_INPUT_EQUIVALENCE=0` turns it off. A test that counts rollbacks to measure how late inputs are needs that, or moves the stick by more than the rules forgive.

**Tested.** 70 recorded games (38 Project+, 12 REX, 12 Cobalt, 8 Combo Mode; about 620,000 frames) played back with every pad replaced by a random one that counts as the same: every frame's checksum equal. The same games with values just past the limits all came apart. Live, two to four players, with human inputs, up to the `awful` link: no mismatch, and the recordings play back on a build without it. With people's own inputs it saved 18 % and 26 % of the frames played again in two matches; kalomaze measured 45 % over 687 recorded games, and nothing to save in 428 of them. Tests: `InputEquivalenceTest.cpp`, `harness/tests/test_input_equivalence.py`. Not tested: a pause, and items (they were on, none was seen).

**Desynced in 0.2.84, its first release (bug report #1274, LIV#184, 2027-01-01).** The C-stick's line upwards was 42 too. Project+'s "C-Stick Jump Shorthopping" (`Source/Injects/MoveDef/C-Stick.asm`) compares its height with IC-Basic[3140], 0.3, as a C-stick jump leaves the ground: up to 25 is a short hop, from 26 on a full one. A C-stick let go on that frame, guessed at 41 and at 12 in truth, was kept as the same: the player who guessed saw a full hop and the other one a short hop, a desync at once. 6 of the 8 desynced games between 0.2.84 players that were looked at (of that evening, UTC 23:42 to 02:55) were this: played back with the guessed height on that one frame, each gives the wrong side's checksum bit for bit. The other two have no C-stick in them.
- The reporter had switched to Standard (4:3) just before. That had nothing to do with it: their game was the right one.
- The 70 games missed it: a pad was replaced by one on the same side in height, so a centred C-stick stayed at height 0, and few games have a C-stick jump let go on the frame that counts.
- What else reads the raw C-stick, in every move script and code file of the three builds: 0 in height, 0.5 (43 and up) and 0.6. None changes IC-Basic[3140], which is in the disc's `Fighter.pac`. For another build, look for LA-Float[34] and [35] in its fighters and injected scripts first.
- Tests: `InputEquivalence.CStickShortHop`; `test_input_equivalence.py::test_c_stick_jumps_let_go_late`.

The Wii has the same rules (`docs/wii.md`, "Rollback on the console").

## Open issues

Resolved in Phase 6: the dual-core divergence (ground-collision list heads, gp-v11), the Peach article crash and the `GXWaitDrawDone` stalls (the GX FIFO ring tail), the 11-frame sync-test bursts (camera quake controller, gp-v12), stopping and re-attaching sounds. Resolved in Phase 8: every failure of the coverage sweep (gp-v13 to gp-v19, the file IO wait). Resolved in Phase 9: the nondeterministic render/effect hang (a load read the base snapshot while the eviction job was still merging into it). Resolved in Phase 12: the Smashville desync from frame 0 (issue 7).

1. **Sync tests must be checked against the ground truth.** Their own check (first run against resimulation) missed a fault that changed the game within seconds. `gprb_mispredict.py` with a recording, `--no-rollback`, and a comparison of the traces is the stronger test; only Mario/Marth FD and Ice Climbers/Olimar PS2 have recordings so far. The closed-loop scenario sync tests (`gprb_synctest.py`) cannot be compared this way.
2. **State outside the set that only rare events touch** is still found one case at a time. `gprb_memdiff.py scan` finds global list heads that point into the set (Phase 8 found three more: camera subjects, archives, and the IO manager's requests, all only touched when objects are created or freed mid-match); DOL objects that the set covers only in part (`dolw-g1`) caused two more (draw strategies, scene records), and the rest of them (nw4r g3d's statics `lbl_804A4540`, `lbl_804A5514`, `lbl_804A7F40`, `lbl_804A9A80`, and a few small ones) are still covered in part; counters and flags need a census (`PPR_GPRB_CENSUS`) and a reason. Known and left alone: the task-id counter `gUnk8059c66c` (ids of objects created in resimulated frames differ between peers; no effect found).
3. **Sessions end with `peer timed out` when the machine is overloaded**: 4 of the 10 `s8` sessions ended between 237 and 13,457 frames, both peers on the same frame and with 0 mismatches, while 10+ other Dolphin instances ran. The GekkoNet silence limit (7.2 s at delay 2) was exceeded by stalls of a starved process, not by the network.
4. The rollback count in the sessions is low (random macros predict well). A harder input model would stress deeper rollbacks between peers; the misprediction test covers that on one instance.
5. ~~The online backend is not registered outside the harness.~~ Done in Phase 7: both frontends register it, and it is the default.
6. ~~The coverage sweep still defaults to an old region set.~~ Every tool defaults to gp-v19 and the sweep to `run/bin/gprb-e642b3ce98` (Phase 8).
7. ~~**A desync from frame 0 on Smashville, seen once** (2026-10-07, the first `test_online_unranked.py` run after the `unranked` merge; log `run/scratch/merge-unranked/unranked.log`). Equal setup keys, the barrier passed, the RNGs seeded alike (`4f960b68 6b6c6b20 5048c23a`), yet at frame 0 (game frame 240) the first RNG word differed (`1240120447` against `2104839129`; the other two equal) and the fighters from frame 2; the host ended at "game set" after 573 frames, the joiner with "peer timed out". It happened at 14:59:2x local time, under a minute before the hour, and Smashville's lighting follows the console clock: the two instances' RTCs may have been on either side of an hour boundary. Two later Smashville games ran identically. Not reproduced. Phase 8 ("The clock and the match start"): no clock-derived value was found that reaches the RNG before the barrier; P1 had entered at the other start point, which the stage's constructor shuffles with `g_mtRand` during the load. The match start now also runs at the stage's constructor if it has not run yet, and the joiner takes the host's start points at the barrier; new log lines show either if it happens again.~~ Resolved in Phase 12: not the clock but a second song pick, with `g_mtRand`, on one machine only after the seeding; the RNGs are seeded again at the stage's construction.
8. **Localhost TCP connections sometimes time out on this machine** while several agents run Dolphins: a harness port another process answered ("another harness client is already connected"), a fresh harness port that never accepted, and the portable Postgres of `OnlineBackend` refusing or timing out its first connections (`CREATE DATABASE`, the services' pools). Runs on 2026-10-07 used one portable Postgres cluster started by hand and `PPHARNESS_PG_URL` (the harness's external-Postgres mode), which held up. `OnlineBackend`'s external-Postgres mode passed the URL before psql's options, which psql on Windows ignores; fixed.
9. ~~**A rare hang in render and effect code that a replay does not always reproduce** (Phase 8). In the gp-v19 sweep `m-yoshi` and `m-ness` first failed for harness reasons, then hung when run again (`m-yoshi` at session frame 4,270 and `m-ness` at 3,865, both in `fn_8005C2B0` ← `fn_80017618`, the effect manager's list walk), then passed when run a third time. Their pass logs (`run/qa/sweep3/work/m-yoshi/`, `m-ness/`; the hung runs' JSON in `run/qa/sweep3-hangs/`) replayed exactly: `m-ness` 3 of 3 to the end; `m-yoshi` 18 of 25 to the end, 7 crashed at session frames 130-1,901 in nw4r ef/g3d code (`fn_8005B6F0` calling a list node's `vtable+0x14`, `fn_80163FAC`, `fn_8019A874` jumping to `0x4E6F6464`), with gp-v18 as with gp-v19; the flattened log never crashed. Two replays that did not crash were byte-identical in all of MEM1 and MEM2 at session frames 300 and 600, and region dumps of a crashing and a passing replay were identical at 50-400. So something in a rolled-back run is not determined by the emulated state alone (host timing, or a host thread touching guest memory), and it shows in effect/render objects. The crashes came in clusters while this machine was loaded (other agents' instances).~~ Resolved in Phase 9: not guest state but a race in the snapshot code. `LoadFrame` read the base snapshot without waiting for the eviction job that `SaveFrame` had just kicked; under host load the job lost the race. On a loaded machine the old build hung in 25 of 25 replays of an `m-yoshi` log, and the fixed build (`001dd0b2df`) replayed its first 2,400 frames identically in 53 of 54 replays (the other was a harness timeout before the start).

## Harness commands

| Command | What it does |
|---|---|
| `frame_trace`, `frame_trace_config` | per-frame rows (frame counters, RNGs, fighters, game set, resim flag) |
| `game_pads` | record, inject and anchor the per-frame pad slots |
| `cpu_trace` | interpreter instruction trace (pc, op, ea, value), optional all threads, N occurrences |
| `mem_chunk_hashes`, `disasm`, `timing_nudge` | memory hashes by chunk, disassembly, emulated-time nudges |
| `gprb_synctest` | arm a sync test (`distance`, `region_set`, `hash_regions`, `start_frame`, `suppress_resim_sounds`, `dedupe_resim_sounds`; Phase 6: `inject_input`, `mispredict_ports`/`mispredict_offset`/`mispredict_every`, `replay_path`, `no_rollback`) |
| `gprb_connect` | network session (`role`, `port`, `host`, `remote_port`, `region_set`, `delay`, `start_frame`, sound options) |
| `gprb_set_selections`, `gprb_status`, `gprb_checksums`, `gprb_stop` | selections, status (phase, peer, `disconnected`, sound counters, save/load cost), confirmed checksums, leave |
| `mm_search_direct` / `mm_search` with `backend="gameplay"` | online hand-off to `Gprb::Session` |
| `gprb_samples` | chunk hashes (and watched bytes) of the region set every N confirmed frames |
| `gprb_census` | granules outside the set written during the match (`PPR_GPRB_CENSUS=1`) |
| `gprb_status` (Phase 9 fields) | `load_evict_waits` (loads that found the base snapshot's eviction job unfinished and waited for it), `load_evict_wait_us_max` |
| `gpu_state` | CP FIFO, PI FIFO, PE control, interrupt cause/mask, deterministic-GPU flag |
| `gprb_sound_state` | the sound archive player's allocated sounds (id, handle, owned/orphaned, duplicate ids) |
| `gprb_status` (Phase 14 field) | `sound_stops_ignored` (resimulated stops of sounds the re-run timeline had not started yet) |
| `gprb_status` (Phase 22 fields) | `following_peer` (this peer runs at the speed of a peer that cannot keep full speed), `peer_fps` (the peer's estimated frame rate), `behind` (this PC missed its own schedule on most frames of the last time sync; sent to the peers), `peer_behind` (a peer says it did, or is a build that does not say) |

Diagnostics through environment variables:
- `PPR_GPRB_DIFF_FRAME=N`: byte diff of the region set, first run against resimulation.
- `PPR_GPRB_RNG_LOG=1`: every `mtRand` call, with 8 stack levels.
- `PPR_GPRB_PROBE=addr,…`: registers (r3-r6, r12, ctr, lr) at those addresses, in every phase of a session (the load and the countdown too).
- `PPR_GPRB_INPUT_LOG`: per-pass input.
- `PPR_GPRB_PASS_LOG=path`: every GekkoNet update of a network session, for `replay_path` (`<path>.<host|join>.m<match>`).
- `PPR_GPRB_DUMP_FRAMES=f1,…` + `PPR_GPRB_DUMP_DIR=dir` (+ `PPR_GPRB_DUMP_FULL=1`): the region set (all of MEM1/MEM2) at every save of those session frames.
- `PPR_GPRB_CENSUS=1`: record non-set granules written during the match (`gprb_census`).
- `PPR_GPRB_INTERP_FROM=<game frame>`: JIT up to that frame, then the interpreter (and a break the harness resumes), for `cpu_trace` of late frames.
- `PPR_GPRB_FORCE_FINAL=<port mask>`: those ports get their Final Smash at the last countdown frame (Phase 8; the sweep's `ffs` group).
- `PPR_GPRB_FORCE_FINAL_AT=<session frame>:<port>[:first],...`: that port gets its Final Smash (`ftManager::setFinal`) before the frame's pass, in every pass of the frame, or with `first` only in its first run, as a Smash Ball broken by a run a rollback discards (Phase 24).
- `PPR_GPRB_EVICT_DELAY_US=N`: every eviction job (the oldest slot merged into the base snapshot) sleeps N µs first, as on a starved machine (Phase 9).
- `PPR_GPRB_EVICT_NO_WAIT=1`: loads do not wait for the eviction job (the behaviour before Phase 9, to reproduce the race).
- `PPR_GPRB_RESIM_AUDIO=advance`: the sound system runs through resimulated passes and their samples are dropped (the behaviour before Phase 14, for A/B runs).
- `PPR_GPRB_TEST_FRAME_COST_US=N`: every pass (a rollback's too) busy-waits N µs more, as on a PC that cannot keep full speed (Phase 22; `gprb_session.py --env-b`).
- `PPR_GPRB_TEST_NO_FOLLOW=1`: no following of a slow peer, Slippi's time sync alone (Phase 22, for A/B runs).

## Commits (`dolphin-gprb`, branch `gameplay-rollback`)

| SHA | What |
|---|---|
| `008e2b663b` | frame-anchored pads, determinism tooling, region mode scaffolding |
| `3a3a9fb0a5` | merge `rollback-fixes` `a1f9ec2685` |
| `55a1f22d82` | region-mode sync test runs (pacing, countdown, stdio, XF) |
| `2605f5b123` | gp-v8, input from the frame |
| `fb111dc1ba` | session end at game set, resim sound counters, quieter per-frame logs |
| `a3b61add52` | GekkoNet handshake from the start barrier |
| `f8156f2735` | resim sound dedupe, next-match guard, setup key, RNG log, aux FIFO guard |
| `ee7a1273cb` | gp-v9 (camera manager), host's init block, register probes |
| `ecbd88b92e` | merge `rollback-fixes` `d36794a6e1` (online client); gameplay online backend |
| `fe35002ead` | session ends when GekkoNet drops a silent peer; gp-v9 by default |
| `e8c3bc2000` | never restore the GX FIFO ring tail (region-set `exclude`); gp-v10 (FIFO tail, slow manager) |
| `980673530a` | pass logs and replays, misprediction sync test, dumps, census, samples, `gpu_state`, `gprb_sound_state`; sound bookkeeping (re-attach, stop) |
| `fade07580e` | merge `rollback-fixes` `ad474c0358` (GameBridge, recent codes, Qt session backend); the PPOM mailbox is excluded from region sets |
| `e7b2076039` | gp-v11 (ground-collision list heads) as the default; sync-test `no_rollback` (ground truth) |
| `d31f69fc54` | sound bookkeeping (`dedupe_resim_sounds`) by default in network sessions |
| `b79fe057cf` | gp-v12 (camera quake controller) as the default; sync-test pass logs; `PPR_GPRB_INTERP_FROM` |
| (fast-forward) | `rollback-fixes` `c27636d256` (Phase 7, the online CSS path) |
| `5870549d59` | gp-v13: nw4r::ef's draw strategies are never restored (Family B) |
| `04d894ad28` | gp-v14: the camera subject list head |
| `6960df9843` | the file IO wait at the loop top (`RunIoWait`); gp-v15: the IO manager's queues and request pool |
| `54e2de9199` | gp-v16: the archive manager's list |
| `d8958f4ea2` | gp-v17: the scene's per-model records, whole |
| `fa8f2e39cf` | gp-v18: the controller configuration's per-port stick state |
| `fd0e89973e` | gp-v19: nw4r::ef's EffectSystem whole, the draw strategies excluded byte-precisely; `PPR_GPRB_FORCE_FINAL` |
| `0422682986` | match start before the stage is built (stMelee constructor hook); start points in the barrier's sync block; probes and RNG log in every phase |
| `e3f0451ed1` | merge `rollback-fixes` `4944245954` (`unranked`) |
| `e642b3ce98` | gp-v19 as the default (frozen as `run/bin/gprb-e642b3ce98`) |
| `7788a27738` | merge `rollback-fixes` `50e800b9d6` (online default hosts) |

## Commits (`dolphin/`, branch `rollback-fixes`, Phases 7 and 9)

| SHA | What |
|---|---|
| `df44299556` | merge `gameplay-rollback` (`b79fe057cf`) into `rollback-fixes` |
| `aedcf62a51` | the gameplay session as the default online backend (registered by both frontends); the lobby; PPOM v2 SESSION/LOCAL in GameBridge; IDLE after a disconnect; OSD DISCONNECTED |
| `da2cf9b595` | DolphinQt: Brawl Online main window title and About; no Project+ Discord link |
| `b882222f2b` | the render window's title starts with Brawl Online |
| `c27636d256` | PPOM v3: per-player port values through the lobby into SESSION, the applied layouts in the setup key; the OSD DISCONNECTED only as a fallback |
| `4944245954` | merge `unranked` (`6449517bc1`): the server's stage list with Slippi's stage pool for every random stage (Unranked, Direct's game 1); Direct's loser's pick is not restricted to the list; PPOM v3 kept |
| `001dd0b2df` | Phase 9: a load waits for the base snapshot's eviction job; job completion with release/acquire order, no write to a finished job; `PPR_GPRB_EVICT_DELAY_US`, `PPR_GPRB_EVICT_NO_WAIT`, `load_evict_waits` (frozen as `run/bin/gprb-001dd0b2df`) |
| `bd9ba09eb6` | Phase 10: `GPUDeterminismMode` defaults to fake-completion; an error when a session runs dual core without the deterministic GPU thread |
