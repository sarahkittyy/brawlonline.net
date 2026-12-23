# The frame-end present

Built 2026-11-30 (Sarah's board, card 1028, from GitHub issue #8 and AlephZeroChill's EmissaryRecomp PR #27 and
brawlonline.net PR #83). Brawl Online shows each frame's picture when Brawl finishes drawing it, and paces each
frame once, at the loop top, before the controllers are read. Both engines, online and offline. About 14 ms less
from a controller read to the screen at the same input delay.

## Why a frame was shown late

Brawl's main loop (gfApplication, docs/gameplay-rollback-status.md Phase 28):

    loop top 0x800171B4 -> logic -> GXCopyDisp of the PREVIOUS frame's picture -> VIWaitForRetrace
                        -> renderNormal (this frame's picture into the EFB)
                        -> fn_80023C70: GXSetDrawSync(0xFFE0) + GXFlush -> frame counter -> loop end

Both engines presented at the XFB copy (immediate XFB), so a picture reached the screen during the next frame,
after that frame's logic and its wait for the field. And the frame's pacing wait (Dolphin's Rush throttle at the
first throttle after the copy; the recomp's scheduler at the retrace) sat between the controller read at the loop
top and the drawing: the read was a wait old by the time the picture was drawn. Measured (BRAWL_LATENCY_TRACE, the
recomp): the old flow presents picture N ~1.7 ms after frame N+1's controller read, ~18 ms after its own.

## What changes

- **Pacing at the loop top.** The frame waits once, at the loop top, then reads the controllers, runs, draws and
  shows. The waits inside the frame take no real time unless the game runs too far ahead (Dolphin: half the audio
  buffer, as Rush; the recomp: 25 ms). Dolphin: `CoreTimingManager::PaceLoopTop`, called by the session's
  `RunFrame` (`Engine::PaceLoopTop`, before `CaptureLocalInputs`, without the session's lock so the network thread
  and the rollback lead keep working) and, outside a session, by the loop-top HLE hook. The recomp: `DetClock::
  PaceLoopTop` from `BrawlOnlineCore::RunLoop`, in a match and at every other live frame.
- **A fresh read after the wait.** Dolphin's SI poll comes just before the loop top, before the wait: the session
  reads the GameCube controller again at the poll's due instant (`HostDecodeReadAt`); offline the SI's channels are
  read again (`SerialInterfaceManager::RelatchInputs`). The recomp already read again at the loop top.
- **The picture at the frame's end.** At the end-of-render token 0xFFE0 the engine copies the EFB with the last
  real XFB copy's settings and presents that; the game's own XFB copy a frame later is still made (guest RAM) but
  not shown. Dolphin: `TextureCacheBase::CopyEFBForPresent` (not cached, never in RAM; every backend that copies
  to VRAM, i.e. all but Null and Software) and `Presenter::ImmediateSwapEntry`; the decisions follow the XFB copies'
  (`PresentStats::OnFrameEndTokenPreprocess` / `OnFrameEndToken`: a re-run's picture is never shown; a copy with no
  token since the last one is shown at the copy, as before). Only while loop tops pace, so only Brawl. The recomp:
  PR #27's `GX_HLE_FrameEndFlush` / `aurora_gx_early_display_copy`.
- **Overlays drawn after the token** (Dolphin; card 1079, 2026-12-01): a mod that draws after Brawl's frame, before
  the XFB copy, is missing from the token's picture. Project Punch's training menu is one: it opens by itself at
  the match start and pauses the game, so the picture stayed on "Ready" and the game looked frozen. A draw between
  a token and the next XFB copy (`PresentStats::OnGuestDraw`, at every primitive the GPU runs) shows the XFB
  copies again, as before, until 120 copies came without one (`FRAME_END_OVERLAY_COPIES`). Brawl itself draws
  nothing there. EmissaryRecomp does the same since bug report #663 (P+'s Debug Mode showed no hitboxes, hurtboxes,
  ECBs or stage collisions: its renderDebug calls run first in the next frame's tasks, after the token): a guest
  draw between a token and the next display copy (`GX_HLE_NoteGuestDraw`, from `GXBegin`, `GXCallDisplayList` and
  a draw command in the FIFO, on the game thread) presents at the copy until 120 copies came without one
  (gx_copy.cpp). The launcher started Project Punch, then Training Mode, in it with `BRAWL_EARLY_PRESENT=0` (bug
  report #614) for the releases before that; Training Mode now plays at the token as online does (Play updates the
  recomp to the latest release first), which shows its match a frame sooner.
- **Dolphin's GPU gets the frame before the wait.** With the deterministic GPU thread (every online session) the
  GPU only gets what the CPU thread preprocessed at its sync slots, and the frame's last commands would wait out the
  loop top's sleep. `Engine::FlushGpuAtLoopTop` (`FifoManager::RunGpuAtLoopTop`) runs at every pass's loop top,
  re-runs too, before the snapshot save. This moves when the frame's GPU interrupts come in emulated time. Brawl's
  draw-sync callback hands the game only tokens below 0xF000 (it issues 0xF000, 0xFFE0, 0xFFF0), and single-core
  and dual-core players have always charged the GPU differently, so the gameplay state should not see it; tested
  below. Still, it is a new simulation version (next section).
- **One more frame for the automatic delay profiles** (PR #83, `Engine::ProfileDelayFrames`, both engines): the
  picture comes ~14-15 ms sooner, so Normal's delay + 1 plays with today's latency and far fewer rollbacks. A delay
  set in frames is kept as set (it then plays ~14 ms sooner, with the rollbacks of a frame less). For a GameCube
  controller and a Wii controller Dolphin decodes on the host (its emulated ones, read after the wait as well:
  `WiiHostDecodeRead`); not for a Wii controller read at the pad thread's pass (a real Wii Remote, EmissaryRecomp's),
  before the wait (`EngineProfileFrames`).

## Versions

- `Replay::SIM_VERSION` 4 (`SIM_VERSION_FRAME_END`): every new game is written as 4. A replay of 3 or less plays as
  it was recorded: the session calls `Engine::SetFrameEndPresent(false)` for it, so neither engine flushes the GPU
  at the loop top, paces at the loop top, or presents at the frame's end; its frames run and look as before.
  Older builds refuse a version 4 file.
- `COUNTDOWN_INPUT_VERSION` 2 (the setup hash): builds before and after cannot play each other; they fail the
  barrier instead of desyncing. Spectating a game of an older build is not supported (players update together).

## Switches (tests only)

- `PPR_GPRB_FRAME_END=0`: a session the old way (both players must set it: it changes the simulation); `=1` forces
  it for every replay, older ones included.
- `PPR_FRAME_END_PACING=0` (Dolphin): the old pacing and present with the new simulation (an A/B inside one match).
- `BRAWL_EARLY_PRESENT=0`, `BRAWL_LOOPTOP_PACING=0` (the recomp, PR #27).
- `PPR_FRAME_END_TRACE=<file>` (Dolphin): S/T/P lines (SI reads, loop tops, presents with their kind).

## Measured (9800X3D, 240 Hz LG windowed, 2026-11-30)

Read -> screen: a controller read (the input trace's L lines) to PresentMon's display time of the first picture
of that frame (windowed, composed).

| | old | frame-end |
|---|---|---|
| Dolphin online, delay 2, 92 ms link (A/B in one match) | 60.4 ms, 0.7% of pictures later corrected | 46.7 ms, 4.1% |
| Dolphin online, automatic delay (2 -> 3 with the +1), 92 ms | 60.6 ms, 0.2%, 1.0 rollbacks/s | 63.7 ms, 0.1%, 0.1/s |
| EmissaryRecomp online, delay 2, every link | 63-64 ms | 47-49 ms |
| EmissaryRecomp online, automatic, both players, 92 ms | 63-66 ms, 3-5.5%, ~6 rollbacks/s | 66-67.5 ms, 0.1%, ~0/s |
| EmissaryRecomp online, automatic, both players, bad Wi-Fi | 51.5-52.5 ms, 10-11%, 5.5/s | 52-52.7 ms, ~5%, 2/s |

Offline, press -> present (the press waits for the next read the game uses; menus):

| | old | frame-end |
|---|---|---|
| Dolphin dual core | 24.3 ms (frames in bursts: read gaps sd 18 ms) | 10.6 ms (sd 5 ms) |
| Dolphin single core | 27.6 ms | 10.7 ms |
| EmissaryRecomp, read -> present | 16.9 ms | 0.65 ms |

On Dolphin the frame-end present gains ~13.7 ms, a little less than a frame, so the +1 of the automatic
profiles costs Dolphin ~3 ms of latency for its far fewer rollbacks; EmissaryRecomp gains ~15 ms (+0-1.5 ms).

Checks: Dolphin's picture at the token is byte for byte the one the XFB copy makes a frame later
(`PPR_FRAME_END_VERIFY=1`: 2,459 menus pictures offline, 16,825 in a match with rollbacks); 50/50 replays of the
corpus (version 2) play on the new Dolphin, every frame's checksum equal, with copy presents and no loop-top
pacing in their matches, and 12/12 with the frame-end present forced on (`PPR_GPRB_FRAME_END=1`: the loop-top GPU
feed does not change the gameplay state); EmissaryRecomp plays them the old way too; new (version 4) replays
recorded by Dolphins, by Dolphin and EmissaryRecomp, play back on either engine; sessions Dolphin-Dolphin
(dual core, and single core against dual core) and Dolphin-EmissaryRecomp through netsim: 0 checksum mismatches.
Not tested: Wii Remotes (Dolphin's emulated ones are decoded on the host after the loop top's wait and get the +1;
a real one is the pad thread's pass, before the wait, and gets none: `EngineProfileFrames`), macOS,
120/144 Hz screens, fullscreen, the Qt Dolphin.exe.
