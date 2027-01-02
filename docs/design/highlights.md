# Highlights (v1, 2026-10-20)

A replay's stats page lists that game's highlights (strings the launcher finds in the recorded
fighter memory) and L+R+Z clips, and plays them in the playback Dolphin. The decisions and the
measurements behind them are in the prototype's DESIGN.md (D:\code\brawl-highlights, local only);
this is what was built. Video export (single clips and the combo movie, §4-5) and the Replays >
Highlights tab of every replay's highlights (§6) came 2026-10-21; manual clips, made on the
seek bar of a replay or a spectated game (§9), 2026-10-24. Not yet: `.bhl` files, a savestate
cache.

## 1. Detection (launcher)

| Where | What |
|---|---|
| `launcher/src-tauri/crates/replays/src/highlights/replay_frames.rs` | Decodes only what the detector needs from a `.brep` (CRC-checked, bounded): per player and frame damage, stocks, status kind, animation frame, motion kind, the attacker's ftEntry id, the player's own id (28 of the 2,248 fighter bytes, XOR-accumulated byte by byte within each `FTRM` chunk) and 10 pad bytes from `FRMS`. |
| `detect_highlights.rs` | The prototype's `timeline.py` + `highlights.py`: conversions (the victim never escapes; 45 free frames end one, or a KO), features, tags (`combo`, `zero-to-death` / `low-to-death`, `fast`, `clean`) and the score. A highlight is a conversion tagged other than `clean`. |
| `lrz_clips.rs` | The clip hotkey (L+R+Z until the player sets another; gfPadStatus +0x0: L 0x40, R 0x20, Z 0x10, the other GameCube buttons as Dolphin's PAD_BUTTON_* bits) pressed together, for a frame or more, marks a clip: 20 s before the hold, 2 s after it, the next one 5 s later at the earliest (Project Clippi's defaults). Only the recording player's presses count (`CLIP_PLAYERS` in `highlight_service.rs`). A replay is searched with the hotkey of its start time (`@common/clip_hotkey`, below). A press after the match's last frame, while the game still shows GAME! (the session and its frames end 20 frames after game set; online the game then goes straight back to the CSS), clips the match's last 20 s (Sarah's board, 2026-11-14): Dolphin keeps the recording player's buttons there and adds them to the file (`AFTR`, docs/design/replays.md), and the hold and the lockout run on across the end. |
| `analyze_replay.rs` | The list's rows: a highlight plays from 1.5 s before its first hit to 1 s after the string (a KO: after the stock is lost). |
| `highlights_worker.rs`, `highlight_service.rs` | On demand when a stats page opens, one replay at a time on a thread of its own (gone after 2 minutes idle), cached in replays.sqlite `highlight_cache` (path, size, mtime, detector version, what was looked for). |

Score (private: the list shows only who on whom): moves, damage / 15, a KO bonus (more from lower
percents), speed, one point a move for a clean string, all scaled by the share of attacks that hit.
Detector version 2 (the user, 2026-10-20) rewards variety: a move whose kind (the attacker's motion
at the move's start) the string already used counts half, and every kind past the second adds 0.75.
Chain grabs and other repeated strings stay, ranked below varied ones.

Checked against the Python prototype with version 1's score (`noVariety`): the 56 replays in
Documents\Brawl Online\2026-10 give the same 1,528 conversions (94 highlights) with every feature
and score equal. The TS decoder takes 1.5 s for all 56 (about 27 ms a replay; 120 ms in the worker
for a 1.5-minute game with the file read). L+R+Z: over those 768 k player-frames the three were
never down together. The threshold was 30 frames (half a second) until 2026-10-24: the user's
clips never showed, as a press meant as a clip is a tap. In 122 replays (2.6 M player-frames) their
7 presses were down 6 to 16 frames, an opponent's 28 and 131, and nothing else 3 frames or more,
so 5 frames it was; then any press (nobody presses all three in a game without meaning a clip).
The clips come from the replay's pads, so a lower threshold
finds the presses of every replay already recorded (a DETECTOR_VERSION bump has the cached ones
looked at again).

## 2. The stats page

`replay_file_stats/highlights/highlight_list.tsx`: rows of the attacker's character icon and name
vs the victim's (teams: the attacker's team vs the victim's), best first, then "Clips (L+R+Z)",
each a scissors icon and the game's players, X vs Y (as a manual clip's row; not "Clipped by"
the recorder any more, 2026-10-24, the user: only the recording player's presses are clips, so
it was always you). A click only selects it (2026-10-24, the user: clicking is for selecting, only
the Play button starts it), a double click plays it as the Play button does (2026-10-24, the
user); ↑/↓ or Tab/Shift+Tab plays the next one at once; Enter plays the
selected one (Play all went 2026-10-24: the playback Dolphin's list buttons, §3, took its place).
A row ends with its favorite star and a Play button, which plays it without touching the selection
(2026-10-24, the user; since the design pass of 2026-11-15, §10, both show when the row is pointed
at, selected or playing, the star always once starred).
Since 2026-11-08 a row also shows, after the star, when in the game it starts
(m:ss, the header's and the Stats tab's clock), and on each player's chip their stocks at that
moment as pips in the player's color (filled left, hollow lost; past 5, "×N"). The results keep the
replay's stage and everyone's stock changes for this (`stageId`, `stocks`; DETECTOR_VERSION 6). A
manual clip shows them when its replay's highlights are known (stocks), and the stage it was saved
with (clips saved before have none).
A Zelda or Sheik shows on a highlight's row (and in its rendered video's name) as the form they
were in for most of the string, from the live fighter's ftKind (bug report #323, 2026-11-22: "would
it be possible for the character icon in the highlights to update based on who you are when you do
the combo"); `forms` on the highlight, DETECTOR_VERSION 7. Version 6 results of games without a
Zelda or Sheik stay cached (`same_as_current` in highlight_service.rs), so only those games are read
again. The game's header and clip rows still show the character picked.
Since 2026-11-15 a row is two lines, the players over when in the game it plays (from-to), with the
stage first and its name and the date in the Highlights tab (§10).
The row playing is shown selected, and follows the playback Dolphin's buttons and stars; it is
shown only while the playback Dolphin is open (2026-10-24, the user). A banner
says what the playback Dolphin does:
starting, loading the replay, **fast-forwarding to the highlight (frame N / target, a progress
bar)**, playing, done, or why it can't (a refused replay; a replay that plays differently here and
ends before the highlight). A click on a replay's row in the Replays tab opens the page (rows can't
be selected: multi-select and its Delete / Select All / Play All bar went 2026-10-24).

Settings > Clips: "Manual Clip Hotkey" (Enable on, L+R+Z), "Disable automatic highlight detection" (off; "Disables
the local highlight detection for replays."; since 2026-12-11 "Automatic Highlight Detection", on while it runs, no
description), and the video output folder (default
`<Root Replay Folder>/Highlights`, `SettingsManager.getClipsFolder`), where renders go (§5).

Manual Clip Hotkey's Configure (2026-11-03, Sarah's board) shows a GameCube controller whose
buttons are clicked into and out of the hotkey (the picked ones glow), then Apply. Nothing reads
the player's controller: the hotkey is GameCube buttons, whatever Dolphin maps to them (a keyboard,
another pad), on every platform. (A first version read the controller through a DolphinTool
`pads` command, which missed a keyboard or pad mapped to the GameCube controller in Dolphin.) The setting `clipHotkeys`
keeps every hotkey set with when: a game is searched with the hotkey of its start, so a new one
makes clips in later games and earlier games keep the clips of theirs (nothing old turns into a
clip, nothing old goes). The cache's `mode` names the hotkey when it isn't L+R+Z, so rows from
before stay. The controller and the icons are Zacksly's "GameCube Button Icons and Controls"
(`components/gc_button_icons`): the controller's face buttons, Start and D-pad are click areas over
its drawing, L, R and Z their icons above the shoulders. Wii Remote and Classic Controller hotkeys
don't exist yet.

A press says "Clip Saved" in the game, Dolphin's OSD message at the top left (2026-12-04). The launcher writes the hotkey to Dolphin.ini `[Online] ClipHotkey` (its buttons, 0 when
Enable is off) and, changed while the game runs, to `clip-hotkey.json` in the online folder (from
the next game: a game goes by the hotkey of its start, as here). The recorder
(`ReplayRecorder.cpp` ClipWatch) watches the recording player's buttons in the frames it records
and says it on the presses `lrz_clips.rs` makes clips of: the first frame all of them are down, at
most one every 5 s, and once in the window after the end. Saved games only (no file, no clip). The
clip itself is still found after the game, in the file.

## 3. Playing (comm file `highlights`)

The launcher writes `{"mode": "highlights", "commandId", "queue": [{"path", "startFrame",
"endFrame"}, ...]}` (no 1 s wait between writes: our Dolphin reads the whole file every 200 ms).
`ReplayPlayback.cpp` arms each replay holding at its end and gives the session the clip
(`Session::SetPlaybackClip`): a seek to its start (forward: on from where it is; back: the newest
keyframe at or before it is put back), then play, paused once its last frame has run. The next item
of the same replay, or a new request whose first item is the replay already playing, goes on in
the running match; another replay ends the match and arms the next. During a clip's fast-forward the
game is muted and one frame in 30 is presented, so the screen moves and the OSD line ("Fast-forwarding
to the highlight... 45%", "(2 of 5)") shows. The status file adds `highlights`, `clipStart`,
`clipEnd`, `seekFrom` and the state `seeking`; the launcher shows it from `PLAYBACK_STATUS` events
for its own `commandId`.

The playback Dolphin's overlay is the replay one (the same seek bar, buttons and hotkeys): a
highlight is its replay with a seek to the clip's start and a pause at its end. The end is a line
(2026-10-24): playing
pauses each time it gets there, also after a seek back within the highlight, and the bar shows it
as a white line while it is ahead; a seek outside the highlight (before its start or past its
end), or Play once paused there, plays on (the replay, until another highlight or a seek into
this one). Until 2026-12-18 a seek to anywhere before the end paused there again, so once a star
had been clicked, watching on from earlier in the replay stopped at that highlight's end (a
player asked on Discord why replays paused at highlights they had not clicked). Each highlight of the replay playing is marked on the bar with a gold
line and a star above it (2026-10-24, the user's request); hovering a star shows where its
highlight ends; a click on the star or the line plays it from its start (`Session::
SetPlaybackMarks`, `PlaybackCommand::PlayHighlight`). The render Dolphin has no marks.

**The list's buttons** (2026-10-24, the user's request). A list's row asks for that one highlight
and adds the list: `"marks": [{"startFrame", "endFrame", "position"}]` (the list's highlights of
that replay, the stars) and `"nav": {"position", "total", "hasPrevReplay", "hasNextReplay"}`.
The overlay's title row then ends with "3/40" and **<< < > >>** ("Previous replay", "Previous
clip", "Next clip", "Next replay"). Their order (`highlight_nav.ts`): the list's replays in the
order they first come in it, each one's highlights by their start, so with Best first the count
and the row playing jump about the list (with Newest first it is the list's own order). < and >
go to the highlight before / after the frame shown in this replay, Dolphin itself from the stars
(a < more than 1 s into a highlight plays it again from its start, as media players' Previous),
and past this replay's first / last one to the replay before's last / the next replay's first;
<< and >> to the replay before / after, its first highlight. What needs another replay is asked
of the launcher in the status, `"navRequest": {"seq", "action", "frame"}`, which plays the one it
picks as a new request; a star or < > played here is told, `"highlightPick": {"seq",
"startFrame", "endFrame"}`, and the list's row follows (both count from 1 for each commandId).
The list is the one played from last: the Highlights tab's section or a replay's stats page.
Another section opened doesn't change what plays, but the buttons go by it from then on; the same
commandId is written again with its stars and count (at most every 400 ms), and Dolphin updates
them without touching the clip (a highlight not in it shows "-/40"; from it the buttons go to the
list's first or last). The launcher answers with any page open (`useHighlightNavigation`, mounted
for the whole window). A replay of another Project+ release asks as a row's click does, in the
launcher's window. Spectating has no list buttons.

**The Replays tab's replays** (2026-10-24): two of the buttons, next and previous replay, and the
count of all replays. A replay played from the
Replays list (a row's play button, or the play button of its stats page) is a `queue` request with
`nav` and `"clips": false`: the title row ends with "12/340  << >>", the count of the folder's
replays as the browser lists them (its filters and sort, every one, not only the rows loaded:
`getAllFilePaths`, as Play selected with Select all), and << >> play the replay before / after it
(`play_from_list.ts`, the same `navRequest`). Its row in the list is shown selected and follows.
Another folder, filter or sort while it plays is the buttons' list from then on (the count shows
it at the next replay). A replay not in the list (opened from a file) plays without buttons.

Measured here (Qt Dolphin, D3D11, other sessions' harness Dolphins running): a cold start to the
first highlight's fast-forward ~7 s; the fast-forward 330-680 frames a second (8,160 frames in 12-25
s); the next highlight of the same replay at once (back: under 0.2 s; forward: from where it is).

Harness: `test_replay.py::test_launcher_comm_file_plays_highlights` (a recorded Direct game; three
clips back and forth in one match, a seek away and a click on the second clip's mark, then on to
the third, a new request in the same match, a clip past the end holding at the last frame, no
checksum differing, one match armed); `test_launcher_comm_file_saves_manual_clips` (end lines,
the list's stars, count, picks, nav requests and updates). Launcher: `highlight_nav.test.ts`.

## 4. Rendering, the launcher (2026-10-21)

Above the rows, one line that stays as the rows scroll (2026-10-24, the user: no "Highlights"
title, no Render as Video tick box): the Highlights tab's search and sort, then **One combo movie**,
**Render (w/ Music)** and **Render (No Music)**, enabled once a row is selected. A click selects
a row (not playing it), shown with a brighter outline; Ctrl+click adds or removes one, Shift+click
selects a range from the last one clicked (Ctrl+Shift adds it), neither playing; Ctrl+A selects
all. The render buttons render the selected rows, a video each, or with One combo movie one video,
in the list's order; queued, the selection clears. No Dolphin window opens: under the buttons each job
shows its name, w/ Music or No Music, "Waiting", "Starting...", "Rendering 45%" (a combo: "Clip 2 of
5 · 45%") with a bar and **Cancel**, then "Saved" with **Show in folder**, or "Couldn't render it:
<why>". Jobs belong to the launcher run (main keeps them; the page shows this replay's, a cancelled
one not at all). A finished row goes (2026-10-24, the user: they never cleared): "Saved" by itself
10 s after it was first shown (the mouse over it holds it, and leaving gives it 10 s again), an
error only with its X; a "Saved" can be closed with its X too. Gone is gone for the launcher run,
whichever replay's page shows it.

Names (DESIGN.md §5, `render_names.ts`): the game's date and time from its replay's name, then who
did what with their characters: `2026-10-20 1635 sarahkitty (Mr. Game & Watch) vs t3o7 (Lucas).mp4`
(a highlight: attacker vs victim), `... Clip by sarahkitty (Mr. Game & Watch).mp4` (L+R+Z),
`2026-10-15 2153 sarahkitty (Mr. Game & Watch) vs Smear (Snake) - combo movie (5).mp4`. Made safe
for every file system, and ` (2)`, ` (3)`... when taken.

Project+ versions (pplus-versions.md): a render request is decided as a play request is
(`DolphinManager.decideRenderReleases`), so a v3.2.0 replay asks first ("This clip is from Project+
v3.2.0", "Download and render"), with no "anyway": a clip renders on its own release or not at all
(`withRenderVersion`). A combo is always one movie (2026-10-21). When its replays are on different releases (the Highlights tab's), each run of clips of
one release in the list's order is a piece rendered in that release's Dolphin (a Dolphin plays one
release's card) to `<name>.mp4.pieceN.mp4`, and the pieces are joined into `<name>.mp4` without
re-encoding (`mp4_concat.rs`), then deleted.

**Joining** (`mp4_concat.rs`): each track's samples one piece after another, copied byte for byte
into one `mdat` after a rebuilt `moov` (one sample a chunk, 64-bit offsets, the tracks
interleaved by time; ftyp+moov+mdat, so it plays as it loads). The three encoders' files differ:
Media Foundation's have no edit list and no B-frames; AVFoundation's and x264's have edit lists for
the encoder's delay (video, B-frames) and the AAC priming and padding, and end their last video
sample's decode duration short of its frame. So: a piece's video lasts from its first frame shown
to its last one's end (its last decode duration made up) and is shown from where the first piece's
first frame is (composition offsets shifted); a later piece's audio drops the priming samples its
edit list skipped, and every piece's audio ends where its edit list ends (last sample shortened);
the first piece's edit list stays, covering the whole. A piece whose sample description differs
adds an `stsd` entry. Measured on real renders joined with themselves: Windows, macOS and Linux
2 and 3 pieces, every frame decoded (966 = 2 x 483, 1449 = 3 x 483), no decode error; audio
within 3 ms of the video after 3 pieces on Windows and macOS; on Linux the video runs one frame
(17 ms) longer per piece than its audio (Dolphin's video has a frame more than its segment).

`render_queue.rs` runs the jobs one at a time in the **render Dolphin**: the playback
Dolphin's command line plus `-b --render` (no window), `[Core] EmulationSpeed` 0 (as fast as the PC
goes: frames are never dropped, the video is timed by the game), `[DSP] Volume` 0 (the video gets
the samples before the volume), not fullscreen, the internal resolution the video's height needs
(`Graphics InternalResolution`: 480p 1x, 720p 2x, 1080p and 1440p 3x: the game's 528 lines scaled
to at least the video's), the job's `[Online] Music`, and synchronous shader compiling
(`Graphics ShaderCompilationMode` 0: the players' skip-drawing default left fighters, HUD and stage
parts out of a clip's first second while the render's own shader cache filled) (`build_render_dolphin_args`). It has its own User folder, `<userData>/render/User`
(its own NAND, Brawl save seeded as the playback one's), so it never shares one with a playback
Dolphin open at the same time; the SD card is shared read-only as for playback. The Dolphin stays
open between jobs with the same release, music and resolution (a next one of the same replay goes
on in its match) and closes when the queue is empty. Progress is read from the comm status every 250 ms: per
clip, its fast-forward weighted at a third of a rendered frame (they run ~600 against ~200 a second
here) and the clip itself. A job fails when Dolphin says so, closes, finishes without a file, or
says nothing new for 3 minutes; Cancel (and a failure) closes the render Dolphin and deletes the
file.
A game that crashed crashes again in its last frame (bug report #1212): Dolphin ends the clip there and
its status says `hung`. The launcher then closes that Dolphin and renders the clips left in another, as
one more piece.

## 5. Rendering, Dolphin (comm file `render`)

`{"mode": "render", "commandId", "output": "<path>.mp4", "queue": [{"path", "startFrame",
"endFrame"}, ...]}`: the highlights flow of §3, each clip recorded, all of them one after another
in one file. A next request for the replay already armed (once the last file is written) goes on in
its match. The status adds `render`, `output`, `rendered` (clips written) and `framesWritten`;
`ended` once the file is complete, `error` with the file deleted (an encoder error, a replay that
can't be played, the match ending before a clip); a new request or Dolphin's shutdown gives up a
render still going, deleting its file.

`Core/Rollback/ClipRecorder.h` (`Gprb::Clip`): the file is H.264 at 60000/1001, 16:9 at the height
the comm file's `height` says (Settings > Clips > Video Resolution: 854x480 at 5 Mbit/s, 1280x720 at
12, the default, 1920x1080 at 20, 2560x1440 at 32), and AAC 48 kHz stereo (192 kbit/s) in MP4, written as `<name>.mp4.part` and named `<name>.mp4` once
complete (a render cut short, e.g. the launcher closed, leaves no half-written video under the
real name; Cancel deletes both). The naming is tried again for about 10 s and then the file is copied, because on Windows an antivirus scanning the new file holds it and the rename fails (bug report #499). The launcher does the same for a combo movie's `.part` (`common/src/move_tree.rs`). The session (`SetPlaybackClip`'s `record`) opens a
segment when the clip's first frame runs after its fast-forward and marks its end, in emulated
ticks, at the clip's pause (or the replay's last frame). The frame dumper reads back every field the
game presents (repeated ones too), at the XFB's aspect-corrected size fitted into 1280x720, and the
recorder pads it to 1280x720; the DSP's samples (`Mixer::PushSamples`, big-endian R/L at the DMA
rate, 32 kHz) are resampled to 48 kHz. Both are kept when their ticks are in the segment and timed
by them, so audio and video stay together whatever the PC's speed; a segment's audio is padded or
cut to its length, and the next segment starts where it ended. The file starts with its first
picture: a segment starts as its first frame begins to run and that frame is shown a field later, so
the field of sound before it is left out (until 2026-12-29 it was kept, and a player had no picture
to show for it). That first picture was drawn two frames before the clip (three when the clip starts
right on a field), in its fast-forward, whose unseen frames draw no scene (ResimHide): the last
three are drawn (bug report #1155: every clip began with a black picture). After a clip's pause ReplayPlayback
waits until no frame has come for 500 ms (the dumper hands frames over a frame late) and ends the
segment. Encoding runs on its own thread with a queue of 6 frames, which holds the emulation back
instead of dropping frames. A render request turns Immediately Present XFB off for that Dolphin (on
by default, for latency): it stamps a frame with an estimate of the next field's time, wrong
whenever the GPU thread is ahead of or behind the CPU's (on macOS 228 of a clip's 300 frames came
with an earlier frame's time and were left out). While a clip records, a readback still waiting
for its frame's end goes to the dumper's thread before the next one is taken. Each segment's log
line counts the frames left out (before it, after it, not newer than the last: the paused frame
drawn again while the clip's last frames come in, ~20 a clip). The overlay and OSD are drawn on the window, not the XFB: they are not in
the video. The input display is, when Show in replays is on: it is drawn into each frame before it
is encoded (brawl-online-core.md §11, Input display).

Encoders are the operating system's, so rendering adds nothing to the download:

| | Encoder | Where |
|---|---|---|
| Windows | Media Foundation's sink writer: the GPU's H.264 encoder unless it is AMD's (vendor VEN_1002 on the first hardware encoder Media Foundation lists), else Microsoft's software one (told to make no B-frames); its AAC encoder ("N" editions need the Media Feature Pack) | `ClipEncoderMF.cpp` (mfplat, mfreadwrite, mfuuid; the two DLLs delay-loaded and looked for first, so Dolphin starts without them) |
| macOS | AVFoundation's asset writer (VideoToolbox H.264, Apple's AAC) | `ClipEncoderAVF.mm` (ARC; AVFoundation, CoreMedia, CoreVideo) |
| Linux | FFmpeg as Dolphin links it (the AppImage's): libx264, OpenH264 or MPEG-4 Part 2, FFmpeg's AAC | `ClipEncoderFFmpeg.cpp` |

Dolphin's own Windows FFmpeg (FFmpeg-bin) has neither H.264 nor MP4, and our macOS build has none.

AMD's hardware encoder is passed over because through the sink writer it failed twice in ways the render can't see coming: all-green pictures with no error (bug report #305, RX 9070 XT) and a frame taken every 1-2 s, the emulation idle and waiting on it, while the process's memory grew until the render crashed out of memory 34 minutes into a 2.5-minute game (#757, RX 7900 beside a Ryzen 9600X's graphics; the shorter clips sat at the same pace until cancelled). Microsoft's encoder on the CPU wrote 600 frames in 0.7 s at 720p and 2.4 s at 1440p on the 9800X3D here, as fast as the RTX 4070's. The log names the hardware encoder ("clip: the graphics card's H.264 encoder: <name> (<vendor>)") and says when it is not used. Not checked on an AMD card (none here).

Qt `--render` (with `--batch`): MainWindow never shows the render widget and boots with an empty
WindowSystemInfo: D3D11 and Metal run without a swap chain, and no window appears at all; on macOS
the process is also background-only (`Common::HideFromDock`: no Dock icon, `lsappinfo` type
"BackgroundOnly").

Measured here (Windows, D3D11, hardware encoder): the 2026-10-20 1635 Room G1 replay's clips
3000-3300 and 6000-6180 in one file, 13.8 s from Dolphin's start to the finished file (481 frames,
video 8.041 s, audio 8.043 s); from the launcher, one highlight 16.5 s from the click with a cold
Dolphin; the 2026-10-15 2153 Ranked G1 (Project+ v3.2.0, on its own card) as a 5-highlight combo
movie, No Music: 26 s after the patch was set up (1717 frames, 28.6 s of video; the first clip's
fast-forward to frame 8334 is most of it). macOS (the M4 Max test Mac, Metal, an hl-src build over
SSH): clips 1000-1300 and 2000-2180 of the same replay, 483 frames at exactly 60000/1001, video
and audio both 8.0417 s, ~13 s from Dolphin's start.

Harness: `test_replay.py::test_launcher_comm_file_renders_highlights` (a recorded Direct game; two
clips into one file, then one more in the same match into another; the frame count; with ffprobe
on PATH, the streams and their lengths).

## 6. Replays > Highlights (2026-10-21)

Replays has two tabs as Home has: **Replays** (the replay browser) and **Highlights**. The header's
Replays button always opens the Replays tab (no longer the last stats page). A replay row's stats
button is a star, "Show highlights" (its stats page, which lists that game's highlights; since 2026-11-08 "Show stats & highlights": the page's Stats tab comes first, this list is its Highlights tab, docs/design/replays.md §9.3). The
stats page's header no longer shows the platform ("Brawlonline" on every one of ours).

The Highlights tab (`all_highlights_page.tsx`) lists every replay's highlights, then the L+R+Z
clips, each row with its game's stage (the stage select's icon from the user's P+ files, and its
name) over the game's date, at the row's right end; no game header. Sorted
Best first (the private score, across games; then the clips newest first) or Newest first (every
row by its game's date, clips with their game's highlights: bug reports #501 and #516, 2026-12-08,
where a clip just made was below every game's highlights and looked unsaved). Play, ↑/↓,
selecting, rendering and combo movies work as on a stats page (`HighlightRows`, shared); a combo of
several games is named after when it was made: `2026-10-21 0845 Combo movie (2 highlights)`.

`all_highlights.rs`: the .brep files in the replay folders (root and extra, 4 levels down),
those whose highlights are in `highlight_cache` (as the file, detector and settings are now) at
once, the others afterwards one replay at a time in the highlights worker with 50 ms between them
(a first run over a thousand replays never bogs the PC down), each sent as an event with the count
done (the tab: "Finding highlights in your replays... 12 of 120"). Opening the tab again starts
over: a fill still running stops at its next replay. Measured here: 54 replays none of which were
cached, all found in 5.4 s.

**Favorites** (the user, 2026-10-22). Every row (here and on a stats page) starts with a star (it ended with it until 2026-10-24), hollow
until clicked, then filled: a favorite. They are kept in the settings (`favoriteHighlights`), each
as `<replay path>|<highlight or clip>|<start frame>` (`favorites.ts`), so a moved or renamed replay
loses its stars, as does a highlight whose start a new detector version moves. The back arrow went
(the page starts right below the tabs); on the left a sidebar as Replays' folders (a select in the
toolbar since 2026-11-15, §10), the same darker
background, the open entry the page's own so it joins the list: **All highlights** (open on
arriving) and **Favorites**, the same list of the starred rows only. A row unstarred in Favorites
stays (hollow) until Favorites is opened again, so the rows under it don't move while playing.

**Search and more sections** (the user, 2026-10-24). Left of the sort, a search box keeps the
rows showing a player whose name or code has the text (any case), in every section: a highlight's
attacker and victim (in teams, their teammates too), any player of the game of an L+R+Z clip or a
manual clip (their rows show them all; until 2026-12-25 an L+R+Z clip was found by its own player
only, never by their opponent: bug report #1065). A free-for-all's third player doesn't bring up A vs B's
highlights. Between
All highlights and Favorites the sidebar has **My Highlights** (highlights whose attacker is this
machine's player: the replay's recorder port, kept in each replay's highlights as `recorderPort`),
**Opponent Highlights** (attacker not me, nor my teammate in a team battle) and **L+R+Z
Highlights** (the clips only; hovering it says "Press L+R+Z in-game to clip the last 20 seconds.",
from `CLIP_BEFORE_SECONDS`). A replay without a recorder port is in neither mine nor my opponents'.
Highlights cached before `recorderPort` was kept get it from the replay's header the first time
they are read (`highlight_service.rs`), written back to the cache, so no replay is analysed again.

**Newest first and folder buttons** (the user, 2026-10-27). The tab opens on Newest first (Best
first was the default). Under the sidebar's entries, at its foot, two smaller folder-icon buttons:
**Open Replay Location** (the Root Replay Folder, `rootSlpPath`) and **Open Rendered Video
Location** (Settings > Clips' Video Output Folder, `<Root Replay Folder>/Highlights` by default);
hovering shows the path, and a folder not made yet (the videos' one is made with the first video)
says "Nothing is there yet: <path>", as Settings > Dolphin's folder buttons do. Since 2026-11-10 the
Replays tab has the same two buttons at the foot of its folder list (`folder_buttons.tsx`, shared);
the folders scroll above them.

**The fighter picker** (2026-12-23), after the player search, is the Skins page's
(`pages/skins/fighter.tsx`), as on Replays. It keeps the highlights the fighter did (the attacker, in
the form they were in), not the ones done to it; the hotkey clips of a player who played it; and the
manual clips of games anyone played it in (`character_rows.ts`). It combines with the category, the
player search and the game icons. A mod's form of a P+ fighter counts as it. In a toolbar under 700 px
it is its stock icon alone, and the category select its icon. New string: "No highlights of {0}.".

## 7. Settings > Clips > Video Resolution, and a playback that never starts (2026-10-21)

Video Resolution (the user's request): a dropdown of 480p, 720p (the default), 1080p and 1440p
(`clipResolution`, @common/clip_resolution). A render job takes it when queued; its row says it
("720p · w/ Music").

"Starting the replay..." could stay forever (the user, 2026-10-21): the playback Dolphin's window
closed while it was starting (seen here: two closed while booting, the banner stayed), so no
status ever came. The playback Dolphin's CLOSED event now clears the list's banner, unless the
launcher closed it itself to start it again on another Project+ release's card (`replaced`: the
request goes on there). The banner has a close button, and after 20 s of starting it adds "Still
starting. If the Dolphin window is asking something, answer it there; or close it and try again."

## 8. Render to video, a whole match (2026-10-21)

The user's request: a replay row has a button left of Show highlights, the clapperboard with a
download arrow taped to its corner (`render_video_icon.tsx`: ClapperboardIcon's board and Lucide's
arrow-down-to-line, the board cut away around the arrow), tooltip "Render to video". A click opens Render (w/ Music) / Render (No Music), as highlights have. It
renders the whole match as highlights are rendered: one render job, the match as one clip,
Settings > Clips' Video Resolution and folder, the video named as the replay is (`2026-10-12 2040 Ranked G1 - sarahkitty2 (Snake) vs sarahkitty
(Lucas).mp4`). `RenderRequest.wholeMatch`: the launcher reads each replay's frames (`match_frames.rs`):
ENDG's `firstFrame` to `lastFrame`, the frames recorded, else (a game that crashed has no ENDG)
the frames decoded. On this PC's 56 replays both give the same frames (9 have no ENDG).

While it renders, the button has a progress ring ("Rendering to video... 42% (click to cancel)";
queued: "Waiting to render"), and a click cancels it. Once done a toast says "Rendered
<name>.mp4"; a failure says why. The job is also listed on the replay's stats page with Show in
folder (`RenderJobInfo.wholeMatch`; the list's hook is `use_match_renders.ts`).

Harness: `test_replay.py::test_launcher_comm_file_renders_whole_match`.

## 9. Manual clips (2026-10-24)

Clips of highlights, replays and spectated games as segments: a Clip button opens clip mode with
a start and end point, ending where Clip was clicked and starting 20 s earlier; in clip mode the
buttons are Cancel clip and Save as highlight; the highlights menu lists them as Manual Clips.

**Dolphin** (`VideoCommon/ReplayOverlayUI.cpp`). The replay overlay's time row has a **Clip**
button left of the time, in the launcher's playback Dolphin whenever a replay of its request is
armed (a replay, a highlight, a spectated game; not the render Dolphin, nor a replay opened
without the launcher: `Replay::Playback::CanSaveClip`). A click enters clip mode: the clip ends at
the frame shown and starts 20 s before it (the match's start at the earliest; at least 1 s long),
drawn on the bar as a blue span with a handle at each end, taller than the bar, and the replay is
paused at the clip's start (2026-10-24), so Play plays it: its end pauses as a highlight's does
(`Session::SetPlaybackStop`). While clip mode is on, the end of the highlight playing does not
pause (nor does the launcher go on to the next one there) and its white line is not drawn: only
the clip's end stops it (GitHub #41, 2026-11-11: a clip over a highlight "will stop mid way at
the point where the automatic highlight would stop"); clip mode ended before that end, it pauses
there again. A handle moves only once dragged 4 px (scaled); from then on it
follows the mouse's movement since the press, never jumping to the mouse, so it can be nudged
back a pixel; a press and release within that is a click and seeks to that end. Letting a dragged
handle go seeks there too, so the screen shows the frame chosen (hovered: "Clip start (1:03)"). A
press elsewhere on the bar still seeks. The row says "Clip 1:03 -
1:23 (20 s): Move the start and end position.", and the buttons are **Cancel clip** and **Save as highlight** ("Clip
saved to Replays > Highlights > Manual Clips" on screen). Clip mode ends with either, or when
another replay is armed. A spectated game holds at its end for it: a set's next game waits until
clip mode is left (spectating.md §6.2, bug report #1288), and Play there plays the clip again. A
live game's clip ends at the live edge at the latest.

The overlay is drawn on the GPU thread, so it never waits on the session's lock: the CPU thread
holds that lock while it waits for the GPU (a match's start flushes the GPU in `StartRunning`). A
Clip click while a highlight's replay loaded hung Dolphin that way (2026-10-24). Every control the
overlay sends (play/pause, seeks, the clip's end line, Save as highlight, the list buttons) is
queued on its own thread ("Replay overlay") and runs in order. When `GetPlaybackInfo` can't get
the lock within 5 ms it says `busy` and the overlay draws the last info it got. Before, a busy
session looked like "no replay", which ended clip mode and dropped a drag.

**Handing it over** (`Rollback/ReplayPlayback.cpp` `SaveClip`): the clip is of the replay armed
(its path as the comm file gave it; the session's replay must still be the one armed). Every clip
saved in the Dolphin's run is in the status file, `"savedClips": [{"path", "startFrame",
"endFrame"}]` (the same frames again are one; 500 at most), written at once. Its star is on the
bar at once and stays for that replay while the Dolphin runs (spectating: that game, until the
window closes or the set's next game; it is a highlight of the game's kept copy afterwards). The launcher reads the
status every 250 ms and once more as the Dolphin closes (`dolphin/src/instance.rs`), so a clip saved just
before closing is not lost.

**Launcher** (`replays/src/highlights/manual_clips.rs`): each clip of a status not seen yet is
kept once in the settings, `manualClips` (oldest first), with what its rows show: the players from
the replay's header, teams, the recorder's port, the game's date, when it was saved. A clip of a
**spectated** game (a file under the playback User folder's `Spectate`, cleared at every start)
keeps a copy of the game in `<Root Replay Folder>/Spectated/<date> Spectated <Mode> G<n> - <names>.brep`
and points at it (`spectated: true`, no recorder). The game may still be going: the copy is cut
after its last whole chunk (it plays as a replay that ended there, as a crashed game's does) and
copied again every 5 s while the file grows, until its trailer is there (or 15 minutes without a
change). The copy is a replay like any other, in the Replays list too.

**Replays > Highlights**: the sidebar's (since 2026-11-15 the toolbar select's, §10) **Manual Clips** (between L+R+Z Highlights and Favorites;
hovering it: "Click Clip on the seek bar of a replay or a spectated game, then Save as
highlight.") lists them newest saved first; All highlights lists them by their game's date on Newest
first, last under "Manual clips" on Best first,
and Favorites the starred ones; the player search applies. A row (§10): every player of the
game (teams: team vs team) over when in the game the clip is (from-to); it plays, renders (named
`<date> Clip - sarahkitty (Snake) vs t3o7 (Lucas).mp4`) and stars as the others do, and has a
remove button left of its Play button (no undo). Hotkey clips have the same button (bug report #1243): the presses
stay in the replay and are found again, so the setting `removedHotkeyClips` keeps the removed ones (replay path, start
and end frame; `hotkey_clips.ts`), left out of every list and of the seek bar's stars. A replay's stats page lists its manual clips too, also
when it has no highlight data (a spectated game's copy). My and Opponent Highlights don't list
them.

Tests: the `manual_clips` tests (a clip kept once with its players; a spectated game copied up to
its last whole chunk, then whole once it ended); harness
`test_replay.py::test_launcher_comm_file_saves_manual_clips` (clips saved in a comm file
playback, listed in the status file, the same frames once, an empty clip refused, the replay
playing on with no checksum differing).

## 10. Design pass (2026-11-15)

A full design pass on the highlights page, which was cluttered (the manual clip icon repeated in
the Manual Clips category; a categories sidebar beside the launcher's two new sidebars), using the
UI design skills the launcher redesign card researched (Impeccable's Operate mode for app
screens, Anthropic's frontend-design, Vercel's interface guidelines, ibelick's baseline-ui).

What made it cluttered (at 1232x723 with the players' rail open, the list had ~565 px):
- the category column took 200 px of it, a third;
- every row was a bordered card ("the SaaS-card kit": identical rounded boxes as the page's
  structure); every player a pill with a 2 px outline; every row a Play circle in the accent (the
  accent is for primary actions, the selection and state, not repeated decoration);
- kind icons (crop, scissors) under section headings that already said the kind, and "Manual
  clips" over a list that was nothing else;
- tracked ALL-CAPS section headings (a named tell);
- the render bar at the bottom with its disabled buttons when nothing was selected.

The page now:
- **Toolbar** (one line, as before): the category as a select with its icon (200 px, the same for
  each so the search doesn't move), the player search, the sort. Its menu lists the six with their
  icons; Hotkey Clips and Manual Clips have their how-to (the old tooltips) under the name.
- **Rows, a list:** flat on the page, no border; raised where pointed at, the accent's tint when
  selected, a stronger tint and an accent ring when playing. 2 px between rows.

```
[stage 48x42]  [char] sarahkitty ●●●○   vs   [char] P+ Player ●●○○          ☆ ▶
               Green Hill Zone   1:31–1:38   Nov 15, 2026 · 2:51 AM
```
  The stage select's icon leads (rows of many games; a replay's own page has none). Line 1 the
  players: character, name, stocks as pips in the port's colour (the colour lives there; no
  outline). Line 2, dim and
  12 px: the stage's name, when in the game it plays as from-to (the old start column, now also
  saying how long; "Starts at ... of the game" on hover), the date. No kind icon or "Clip (0:20)".
- **Actions** at the right (star, remove for a manual or hotkey clip, Play) show when the row is pointed at,
  focused, selected or playing; a starred row's star always. Play is the plain icon, the accent
  when hovered or playing.
- **Section headings** only in a list of several kinds (All highlights, Favorites), sentence case,
  13 px, dim. On Newest first (2026-12-08, bug reports #501 and #516) the kinds are mixed by date, so
  no headings: a clip's row has its kind's icon (the select's scissors or crop, the heading's name on
  hover) before its from-to instead.
- **The render bar** shows only with rows selected (a click selects one), with the keys' hint.
- **The smallest window** (980 px with the players' rail open, ~450 px of list; names must not be cut
  off): under 600 px of toolbar the category select is its icon only (the name in
  the menu); under 520 px of list the rows drop the stage picture (its name stays on line 2). Each
  later side is "vs" + side kept together, so players that don't fit on one line break before a
  "vs" ("KoF_comatoast" / "vs sarahkitty"), never inside a name; the 1v1 that shortened names
  (adaebbd9) is gone. Less room is kept at the right for the hidden buttons (78 px, 110 with
  remove). Under 600 px of list every row is tighter (gaps around "vs" 8 px, in a player 4 px,
  between pips 2 px, so a 1v1 that just fits does not wrap): sarahkitty vs KoF_comatoast needed 327 px and now 305, so it stays on one
  line in a 425 px row (323 px for the players).
- **Teams** (2026-11-15; the order and layout of the players made no sense: the
  second team wrapped inside its "vs", one player a line beside it): a line per team, the first
  with an invisible "vs" so the names start in one column, the players in columns across the teams
  (a grid of `--team-size` columns), "vs" centred on its line. A team is never more than one line
  (two lines at most, one team on each): the columns grow alike up to their names' widths, so a line too narrow
  shortens the longest names (an ellipsis); under 600 px of list the gaps are tighter. At 980 px with
  the rail open, 2v2 names of 13 characters still fit whole. The order is unchanged: a highlight's
  attacker's team first, the attacker first in it (as X vs Y in a 1v1); a clip's teams by team.

Looked at in a scratch launcher (worktree build, a copy of the profile without the login, Sarah's
replays) at 1232x723, 980x723 and 980x450 (rail open and folded): All highlights, the category menu, Manual Clips, hover and
selection, a replay's own Highlights tab.

## 11. The seek bar's redesign, stars in every replay, Render from clip mode (2026-11-20)

The in-game replay / spectate seek bar was more functional than pretty;
highlights showed only when a replay was started from a highlight; nothing could be rendered from
the game; and Auto play could drag a spectator away from a game they wanted to clip. She approved
a mockup (run/scratch/overlay-mock, not in the repo) and answered: the played part in the
launcher's colour; every highlight, hotkey clip and manual clip as a star; Render only from clip
mode, as mocked; Auto play counts down "Next game in {} s." with an X on its left and a ring on its
right, held while in clip mode; -5 / +5 buttons.

**Look** (`VideoCommon/ReplayOverlayUI.cpp`; the same file is `core/ui/src/ReplayOverlayUI.cpp` on
the emissary branches, so a merge of main carries it). No box: the bar runs across the bottom (28 px
in from each side, scaled) over a dark fade drawn behind every window. Above the controls' row, the
track (5 px, 7 px under the mouse) with what has played in the launcher's colour and a white knob
ringed in it; each star's highlight is a gold span on the track with the star over its start (lit
while hovered or playing), solid up to the frame shown and faint past it (bug report #946: a
translucent span over the played colour hid how far into it the frame shown was); the desync mark
is red; the playing highlight's end line stays white.
Hover tips (the time under the mouse, "Play this highlight (2:31)", "Clip end (2:33)") are boxes
above the bar. The row: play / pause, -5 / +5 (as the Left / Right hotkeys), the time ("1:44" and
"/ 4:05" dimmed), LIVE (red) or GO LIVE -14 s when spectating, "Seeking...", "Buffering..." or the
catch-up line when there is one, the speed when not 1x, then the title and the players ("vs"
dimmed), clipped before the right side: Clip (scissors), the list's count and buttons (|< <* *> >|),
and the fold chevron at the right end. Folded: a 3 px line in the launcher's colour along the
window's bottom and a chevron up at the bottom left. Clip mode: the bar outside the clip dimmed, a
blue box over it (the colour opposite the launcher's, gold for a blue launcher) with the knob and a
grip at each end; the row keeps the time and frame and adds "Clip 2:13 - 2:33 (20 s)" (until bug
report #946 clip mode had no knob and the clip's frames in place of the time), and has Cancel
clip, Save as highlight (star) and Render (w/ Music) with a menu (the chevron right of it) for
Render (No Music). Text is the chat's Noto Sans at 14.5 px (scaled). Every word is one the overlay
or the launcher already had, but "Next game in {} s." (Sarah's wording).

**The launcher's side** (`<comm>.overlay.json`, written by `dolphin/src/instance.rs` write_overlay for
every playback Dolphin, from `renderer/lib/dolphin/use_playback_overlay.ts`): `accent` (the page's
`--accent-primary`, looked at every second, so a Theme Color change shows at once; the plain grey
#d0d0d0 without it) and `toasts`, the renders asked for from the game. Dolphin reads it every poll
(200 ms) and draws the toasts at the top right ("Clip (0:20)", "Rendering 42%", a bar in the
launcher's colour), also with the seek bar hidden; a finished one stays 6 s. They go under what the
program draws in that corner (EmissaryRecomp's FPS box, Dolphin's speed, VPS and graph boxes:
`ReplayOverlayUI::SetTopRightBoxBottom`). `training` is the replay
Play from here is offered for ([training-mode.md](training-mode.md)).

**Stars in every replay** (`replays/src/highlights/replay_marks.rs`, `DolphinManager`'s `replay_marks`): a
replay played as a replay (`normal` / `queue`: the Replays list, Play selected, Match history) gets,
once known, every highlight found in it, every hotkey (L+R+Z) clip and every manual clip, by start,
each once, 500 at most: the same request written again with `marks`, each with its `path` (a queue's
other replays don't show them). Dolphin now reads `marks` for any request but a render or a
spectated game, and a clip saved in this run that is one of them is one star. A star plays its clip
in the running match and pauses at its end (the session's PlayHighlight, as saved clips' stars
always did); the Replays list's < > (shown while the replay has stars) go from star to star in it.

**Render from clip mode** (`Replay::Playback::RequestRender`): saves the clip as Save as highlight
does (so it is a Manual Clip, spectated games' copied) and lists it in the status,
`"renderRequests": [{"seq", "path", "startFrame", "endFrame", "music"}]` (every one of the
Dolphin's run). The renderer's hook waits for the Manual Clip (up to 20 s: a spectated game is
copied first), then queues the render as the Highlights tab's Render does (the file named as a
manual clip's, `<date> Clip - <players>.mp4`; the version and update checks as always), and the
toast follows its RENDER_PROGRESS.

**Second round** (2026-11-20, on the build): Render should show on a star once the overlay knows
for sure the player is watching that starred highlight; the seek bar froze while a seek ran; the
clip's box looked a little askew.
- **Render on a star**: while a star's highlight is being watched (from its star, a list's row or
  < >: reached and playing, or paused at its end; not on its way there, third round) the row has
  Render (w/ Music) and its menu left of Clip; a seek away from it or playing past its end hides
  it.
- **Third round** (Sarah's QA on staging, 2026-11-20): the star being watched, and any star still
  rendering, has a blue outline; once a render of it is asked the row shows that render's state
  instead of Render ("Waiting" until the launcher has it, "Rendering 42%", "Saved" with a folder
  button; Render again after an error or a cancel); a finished toast has a folder button too. Both
  folder buttons put `"showRender": {"seq", "id"}` in the status and the launcher opens the file
  explorer at the video (`shell.showItemInFolder`). The launcher keeps every render asked for from
  the game in the overlay file (24 newest, `toast` false once a finished one's 6 s are over), with
  its job id, the replay as Dolphin asked for it and its frames. The toast's label is Dolphin's
  clip mode wording, "Clip 2:13 - 2:20 (7 s)" (the request's `label`; it said "Clip (0:07)", the
  length, read as a time).
  It isn't saved as a Manual Clip (`RequestRender(.., save false)`, the request's `"clip": false`):
  the launcher names the video from the replay's own highlight or hotkey clip (`findHighlight`),
  or the Manual Clip it is.
- **The overlay during a seek**: the frames before a seek's target run unseen (a keyframe put
  back, then up to 5 s of frames; a short jump forward), and nothing was presented until the
  target, the overlay included. Now, at an XFB copy that isn't presented (Immediate XFB, this
  Dolphin's default: `PresentStats` decides it with the copy's present on the CPU thread, and
  `BPStructs` redraws where it would have swapped) or a VI field that isn't (`Video_OutputXFB`), of
  a replay's seek (`Session::RedrawUnshownFrameDue`, at most every 33 ms; never online, nor while
  rendering), `Presenter::RedrawLastFrame(false)` shows the last frame again with the overlay
  drawn ("Seeking...", the knob where it goes), not dumped to a video. Counted in the playback
  status' `seek_redraws`. Long seeks forward already showed a frame in 30. Also: once the
  countdown of Auto play ran out with no line from the launcher, the pill keeps "Next game in 1
  s." rather than the X and the ring alone.
- **The clip's box**: the bar is laid out on whole pixels, and the box's top and bottom edges are
  filled bars rather than a stroked rounded rectangle, whose anti-aliased edges stepped a pixel
  partway along at fractional positions (its sides are under the grips).

Tests: the `replay_marks` tests, `playback_overlay.test.ts`, the `spectate_client` tests (Auto play waits
for `next`; the X ends the wait); harness `test_replay.py::test_launcher_comm_file_saves_manual_clips` (a replay's stars from a
rewrite, only its path's, one with a saved clip; a star playing and pausing at its end; Render with
and without music in `renderRequests` and `savedClips`; the overlay file read and a broken one
ignored; Auto play's countdown on a finished stream, held in clip mode, then `next`, and its X).

## 12. Clip and Render in room watch (2026-11-26)

Clip was missing while watching a room's game sitting out. Room watch gets Clip and Render; a game
watched sitting out is written to a file only once something of it is clipped, reaches the replays
only then, and is discarded otherwise.

A room's game watched while sitting out (or after joining during it, `rooms.md` §1.3) plays in the
player's own netplay game (Dolphin, or EmissaryRecomp: the same core), not in the launcher's
playback Dolphin, so its seek bar had no Clip: `Replay::Playback::CanSaveClip` needs the
launcher's comm file, and the watched game was only in memory. Now, without a comm file, Clip,
Save as highlight, Render (w/ Music) / Render (No Music), a star's Render and the render's folder
button are room watch's (`Online/RoomWatch.h`), with the overlay unchanged:

- **The game's file.** A watched game stays in memory, as before. Once a clip of it is saved (Save
  as highlight, or clip mode's Render) it is written to `<Online>/RoomWatch/<game uid>.brep` (the
  chunks as they came, a live replay file), and on as more comes, to the game's end (or what came
  before B). A game nobody clipped is never written. The folder is cleared at the game's next start
  (Rooms' first file step), by when the launcher has its copy.
- **The launcher.** The game lists its clips and renders in `<Online>/room-watch-clips.json`
  (`{version: 1, run, savedClips, renderRequests, showRender?}`, the fields of the playback
  Dolphin's status; written after the game's file, so a clip read is of a file that is there). The
  launcher reads it every second while a netplay game is open (`dolphin_base/src/room_watch_files.rs`) and
  hands it on as a playback status of its own: Manual Clips keeps each clip as a spectated game's
  (§9: a copy in `<Root Replay Folder>/Spectated`, "… Spectated Room G2 - A vs B", followed while it
  grows; the clip in Replays > Highlights > Manual Clips), and the renders go to the render queue
  as the playback Dolphin's do (§11). So only a clipped game reaches the replays.
- **The seek bar's launcher side.** The launcher writes the playback Dolphins' overlay (its colour,
  clip mode's, the renders' progress and folder buttons) to `<Online>/room-watch-overlay.json` too;
  the game reads it in the same file step. Room watch's bar now has the launcher's colour as well.
- **Stars.** A clip saved shows as a star on the watched game's bar at once, as in the playback
  Dolphin; a click plays it again.

Defaults (not asked): the RoomWatch folder is the game's (`<User>/Online/`, next to its other
launcher files) rather than the replay folder, so nothing lands in the replays unless the launcher
keeps a clip; a launcher started while the game still runs reads the clips file again and keeps
each clip once (a watched game's copy is found by its source file, named by the game's uid).
Checked by `harness/tests/test_room_watch.py::test_a_sitter_watches_the_rooms_game` (game 1 clipped
and its file whole after the game; game 2 not clipped, never written) and the launcher's
`room_watch_files` / `manual_clips` tests.

## 14. The Highlights tab's filter (2026-12-23)

Filters, a button of the toolbar, folds out a section between it and the list, which lists the highlights that fit the
player's own idea of one in place of the detector's. Quick picks (Combos, KOs, Zero to death, Fast, No missed attacks) are
a line of tiles and set some of the limits under them, alone or together; the limits, four to a line (two in a narrow
window), are a KO at the end, moves, damage, the victim's % at the start, the most moves within one second, inputs per second,
different moves and missed attacks. There is no search button: the list and the section's count follow each change, a slider's
once it is let go. It was a popover first, which covered the list it changed.

The section stays under the toolbar as the list scrolls (`headerBelow` of `HighlightRows`); in a window under 680 px
high only the toolbar stays, or the rows would have no room. The button and Hide fold it away with the filter still on: the
button has how many limits are set. The filter and whether the section is open are kept (`highlightFilter` and
`highlightFilterOpen` in the page's local storage); Reset goes back to the detector's list. It is this tab's alone: a
replay's own page and its seek bar keep the detector's highlights. With a filter on, All highlights has no hotkey or manual
clips, which have nothing it measures (bug report #1275, 2027-01-01: they stayed listed until then, so a player who made
about one a game saw "34 highlights", selected all with Ctrl+A and got a combo movie of 2,652 rows, nearly all clips of
22 s). In the clips', manual clips' and Favorites' lists the button is greyed and the section away, and nothing is left out.

The detector's results can't be filtered for this: they are the strings with a tag only (about 3 a game), without what was
measured. More than half of the KOs of 3 moves or more have no tag. So every string of 2 moves or more (about 20 a game),
and every highlight, is kept with its numbers:

| Where | What |
|---|---|
| `highlights/strings.rs` | `highlight_string_files` and `highlight_strings` in replays.sqlite: a replay's strings, and what its rows show of the game. Made when first used, not by a migration: an older launcher takes a database with a migration it doesn't know for a broken one. `STRINGS_VERSION` is bumped when what is kept, or how strings are found, changes. |
| `highlights/string_search.rs` | Finds the strings of the replays not looked at yet, newest first, one at a time in the background; and the searches. |
| `highlight_filter.tsx`, `use_filtered_highlights.ts` | The section, and the page's side of a search. |

A replay looked at for its highlights has its strings kept from the same reading. The older ones are read again the
first time the filter's section is opened, so someone who never uses it pays nothing (0.13 s a replay in a debug build, and the pause
of 50 ms after each); closing the launcher loses nothing. While that goes on the list is searched for again every 3 s,
under the bar that counts the replays. A search is of the table alone and reads no replay. The page asks for one at a
time, then for the newest one wanted, never for those between (bug report #1066: picks clicked quickly queued a search
each, and the list and every other call to the database waited for all of them). The bar is under the section, not above
the toolbar, so the picks stay under the mouse. An answer has 20,000 strings at
most, the first in the list's order; the count then has a "+".

Favorites also has the starred highlights only the filter finds, whether it is on or not (`starredHighlightStrings`).
