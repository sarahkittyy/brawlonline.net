# Brawl Online on a real Wii

Project+ 3.2.1 on a console, against launcher players and other consoles: Direct, Unranked, Ranked, rooms, chat, rollback
and less input lag. The port is by Hero88go and Seimy (GPL-3.0-or-later, https://github.com/seiiimy/brawl-online-wii);
taken in from `d6d8672` and kept up to date with the plugin here.

| Part | Where |
| --- | --- |
| The app (Homebrew Channel): sign in, updates, starts the game | `wii/app` |
| The Wii Menu channel that the app can add | `wii/channel`, `wii/app/channel.h` |
| The game plugin, built with `WII_NATIVE=1` | `game-code/PPOnline/source/wii`, `PPOnlineRollback`, `PPOnlineChat`, `PPOnlineRooms` |
| Less input lag, alone and for online play | `tools/wii/low_lag_card.py`, `tools/wii/lag_codes.py` |
| Builds, signs and lays out what a Wii downloads | `tools/wii/release.py`, `.github/workflows/wii.yml` |
| The launcher's card, with a player's own skins | `launcher/src-tauri/crates/wii_card`, `launcher/src/wii_card` |
| The page with the downloads | `website/wii` (brawlonline.net/wii) |
| A console and a PC in a real match, in Dolphin | `harness/tests/test_wii_online.py`, `test_wii_ranked.py` |

The desktop plugin is the same file, byte for byte, as without the port: everything of the Wii's is behind
`WII_NATIVE`.

## Rollback on the console

A PC runs the game several times faster than the screen and saves its whole state every frame. A Wii can do neither.

- **Saving costs only what changed.** The game's state is mapped through a page table with every page read-only. The
  first store to a page in a frame traps, the handler copies that page (4 KB) and lets the store go on. A saved frame is
  the few pages the frame wrote, and going back copies them back (`rb_mem.cpp`).
- **A save is taken while the console waits.** Before a frame whose input isn't here yet there is nothing else to do, so
  its snapshot is taken then, not in the frame's own time (`rb_match.inc`, `early`; rooms: `mesh_game.cpp`).
- **Not every guessed frame has one while time is short.** Frames played again keep a snapshot only every third frame
  (`Gap`). A wrong guess goes back to the last snapshot before it, which plays up to two frames more and saves the others'
  cost. After a correction the first guess always has one: the next correction goes there most.
- **Frames played again are cheap.** Their scene is not drawn, no sound starts twice, no picture is made and nothing
  waits for the screen (`rb_replay.cpp`). Also left out: the matrices a fighter's, item's or weapon's skin is drawn with,
  and the plugin's own text (names, ping, chat). What is left is the game's logic, and three things that look like
  drawing but aren't only that:
  - The pass over all of a model's bones at the end of its turn, 8.6 % of such a frame. The logic asks for its bones one by
    one, so the pass looks spare, and without it every bone asked for was the same, except when a fighter comes back into
    play after a KO. It gets a new pose outside its own turn, and its hurtboxes have to find the old one until then. Tried
    2027-01-01: a few values differed each time, and one run desynced.
  - The walk through the scene, 2.5 %: effects are freed while they are drawn (`docs/gameplay-rollback-status.md`,
    Phase 28, the same on the PC).
  - The colour blends of renderPre, 1.3 %: they count time.
- **A new frame is drawn with less work** (`rb_draw.cpp`). The chip gets the same commands; left out is what nothing
  reads. The scene is drawn in some seven passes, and each worked out the matrices of 32 cameras and 32 fogs and went
  through 128 lights, where one or two cameras, a fog and a few lights are in use: now a camera or fog is worked out when
  something asks for it. A material asked for each of eight textures, mostly empty ones. And parts that always missed the
  caches are fetched ahead.
- **The depth follows the console.** Each match measures what a frame, a frame played again, a save and a restore cost,
  and allows only as many guessed frames as can be made up for within about two refreshes: at most seven with two
  players, one with four. Past that the game waits for the input.
- **The module is loaded at the first main menu.** The file needs 0.9 MB for a moment, and once four fighters are there
  no heap has that: a session that began with doubles had no rollback at all.
- **A wrong guess the game reads the same is no mistake.** A stick that moved inside its dead zone or past its full tilt,
  a resting C-stick, a trigger that isn't Shield: the frame stays as it was played (`rb_same.cpp`, in 1v1, rooms and
  doubles). Who has it doesn't matter to the other side. It counts for GameCube controllers only, the other player's
  as they reach the game, and only while Project+'s own input code is the one that was checked; any other input code
  rolls back as before. The rules and their limits are the PC's (`docs/gameplay-rollback-status.md`, "Corrections the
  game cannot see") and `tests/test_wii_same_pads.py` compares the two: change them together.
- **It isn't free, but one picture is in hand.** A correction and the new frame after it seldom fit in one refresh.
  A finished picture is always waiting for the screen, though, so a frame that is done up to a refresh late is still
  shown in time, and the frames after it make up for it. Only when that is used up does the screen show the last picture
  once more. Input delay makes corrections rarer, below.
- **What comes during a correction counts at once.** Before each frame that is played again, every input that arrived
  meanwhile is taken: it is used for the frames still to come, and if it makes one just played wrong, the console goes
  back right away (`rollbackTop`; rooms: `MeshRb::top`). Until 2027-01-01 it waited for the next new frame, which then
  began a second correction, and with a stick in motion that was the usual reason for a repeated picture.
- **Memory decides the cost.** The CPU reads the second memory (MEM2) at some 140 MB/s, and saving a frame copies
  about 220 pages. So `l2Features` switches on what the game leaves off in the L2 cache (64-byte fetches, a second
  castout buffer, a second miss under way), as libogc's `L2Enhance` does. That happens once, when the module is loaded
  at the main menu, and it makes the whole game faster. The game counts on 32-byte fetches in one place, though: a
  skeleton worked out in the locked cache goes to memory by DMA, past the caches, and a 64-byte fetch of what lies beside
  it brings its old last matrix back. That is the one a fighter's shield hangs on, so shields were drawn the size of a
  fist, or jumped between small and big, in some matches, offline too. `dropEnds` takes those lines out again right
  before each such DMA. (Dolphin has no second cache and never shows this.) Pages are copied by the CPU or by the locked
  cache's DMA:
  `measure` checks and times both at the session's first match and takes the faster one that is right. The caches' work
  for all pages comes first and the copies after it: between two copies the same work waits for the bus and takes four
  times as long.
  The copies lie in what is free of both memories, and MEM1, which has room for some 300 pages (about one frame), is
  read three times as fast. `gather` hands those out first: 9 of 10 pages a rollback puts back come from there, and it
  takes a quarter less time on the cost-model stand-in (3.8 ms to 2.8; not yet measured on a console). That share goes up
  and down with how many snapshots are held: of two, one lies mostly there and the next hardly.
- **No address that the game doesn't have.** While a match can go back, `rb_mem.cpp` has all of memory a second time at
  0x40000000 and 0x50000000, where nothing traps. A float in a register is an address there: 2.0 is 0x40000000. The game
  never follows one, but the processor does, ahead of time, behind a branch that it guesses wrong. Until 2027-01-02 the
  first memory's second address went on for 32 MB. The console has 24, and the numbers 16 to 32 led into the 8 that are not
  there (in Dolphin with the other side of each branch looked at, in three of eight pairs of fighters, twice first at
  1.5 s). Brawl maps exactly the 24. It is the suspected cause of Wiis that stopped altogether in the first
  seconds of a match; no console has shown it yet. So: a new BAT covers memory that is there, and nothing else. The second
  memory's is still 64 MB, where Brawl maps 56: one BAT is left and it would take two. `restorePages` looks ahead into
  those last 8 MB, IOS's, after nearly every rollback, and nearly all matches get through that.
- **What only the picture needs is not saved.** A fighter's bones as the camera sees them fill six to nine pages. The game
  works them out again for every picture, writes them whole through the locked cache, and only the graphics chip reads
  them. `boRbViews` keeps what was there before the first ones, and from then on no snapshot copies these pages and a
  rollback leaves them as they are, until anything else writes to them: a model goes away, or Zelda changes into Sheik and
  the memory is another's. The PC saves them still, which changes nothing: the checksum is over other things. 12 to 16
  pages fewer a save with two fighters. On the cost-model stand-in 0.2 ms less a save, and as much less going back (not
  yet measured on a console). Test builds fill these pages with junk after every rollback: nothing came out differently.
- **Of a page that is only partly the game's state, only that part is saved.** About 37 of some 240 pages a frame are
  partly something else's, and the state is a third of them (`spanOf`). 0.3 ms less a save on the stand-in (not yet
  measured on a console).
- **The Wii Remotes' driver is left alone.** It keeps two pools of buffers in the WiiPad heap, 84 of its 90 KB, and the lists
  of the free ones in its own memory, which no rollback touches. Until 2027-01-02 a rollback put the buffers back without
  the lists. If one had been used in those frames (rumble, a Classic Controller plugged in), the list of free ones ended
  early, and when the game got there, in the match or minutes after it, the console stopped at 0x8022f050, address 0 (bug
  report #1300). `cutRemotePools` takes both pools out of the state. The rest of that heap is the game's own, its queue of
  pads among it, and goes back as before. Only with a Wii Remote connected. The PC client's set has the whole heap still.
- **The pages that are copied are nearly all written.** A third of them end a frame as they began, which looks like waste,
  but the game does write to them, with the same values. Only some 7 of 215 copies a frame are of a page that had gone
  quiet, and no other rule for when to look again saved 0.02 ms (two matches written down, 3,400 frames).
- **It checks itself.** A self-test looks at every kind of store once a session. If one doesn't trap as it should, or
  memory is short, the match is played without rollback, waiting for both inputs. The checksum of every eighth
  confirmed frame is compared with the other side's.
- **The echo is ours.** The sound interrupt runs the game's reverb and delay five or six times a frame, new or played
  again, and AX's own code took about 1 ms of every frame. `rb_reverb.cpp` does the same arithmetic two samples at a
  time, reading ahead, and leaves out a channel while it is silent. Every sample and every word it leaves in memory is
  the one the game's code gives, so that code can go on at any call. One exception: an echo that has died out goes round
  with samples of -1 for good, and is left out too.
- **The game's own logic waits less for memory.** Some 60 % of a replayed frame's time is waiting, not arithmetic, and it
  is spread over the whole game (simulated). `rb_speed.cpp` changes six places in the game's code while a match can go
  back; no arithmetic is touched, so every result stays the same to the bit. Skeletons are worked out in their own place
  instead of in the locked cache (the game has both ways): with it the game wrote the matrices out, fetched them by DMA
  and called OSYieldThread until they were there, some 700 times a frame. The next bone's matrices are asked for ahead of
  time, blocks of zeros are made in the cache without fetching them first, and process__6gfTask finds its function
  without the jump tables. On the cost-model stand-in 0.18 to 0.39 ms less for each frame, new or played again, of 4.4 to
  6.2 ms played again (three matchups); not yet measured on a console. What differs in memory afterwards is the same as
  between two runs of the old code, the sound system and threads' stacks, and up to 24 bytes behind a few arrays of
  camera matrices, which the DMA filled up with leftovers. Test builds switch the places in turns (`turns.want`).
- **Project+'s code handler is missing from every refresh.** It goes through some 1,900 codes in the retrace's
  interrupt, before a frame can start. `rb_quiet.cpp` writes only what differs, compares long codes word by word and has
  the next codes' places fetched while one is looked at. It knows nothing of the list: any card's codes do the same, in
  the same order.

## Input delay

A player's own delay only smooths their own screen, so a Wii may use more than the PC it plays and costs that player
nothing. Smooth (the default) on a console takes the least delay with which 99 of 100 frames need no more played again
than the console can do (`include/wii/delay_tuner.h`). A player's own number stays what they chose.

Three things decide it, all measured in the match:

- **What the connection asks for**: with how many frames of delay 99 of 100 inputs would have been there. The longest hole
  in the connection, up to half a second, is left out: no delay covers that, and a single bad moment changes nothing.
  How far the two games' clocks still are apart, at a match's start or after a stall, is taken off: that passes by itself.
- **How many frames this console can play again within a refresh** (`fits`): the correction, the frames again, the new
  frame and its snapshot have to fit in 16.7 ms, with a twentieth to spare. For one frame it may be a twentieth more
  than 16.7 ms instead: the picture that is always waiting covers it, also when inputs are wrong several times in a row.
  For two frames it doesn't. The cost is that of these fighters on this stage, so nothing has to be known about either:
  two Foxes on Final Destination leave time for one, four fighters for none.
- **Pictures that came late because of an input**, which ask for a frame more. They are counted by the screen's own
  refreshes (`latePicture`), not by the time between two frames: a frame that begins late is usually shown in time.

The delay is the first less the second. **It settles once and then stays**: players feel a delay that changes while they
play, and until 2026-12-31 it followed the connection all match long (one went from 2 to 6 frames). A game starts from the
ping. Nine seconds in, countdown included, the five seconds before say whether that was right, and it is put right in one
go. The first four seconds don't count. The next game against the same players starts from what the whole last one asked
for, and changes only if another fighter or stage leaves time for more or fewer frames. When a connection gets worse
after that, pictures come late instead.

**The other side runs one frame ahead** as soon as this console would need more than one frame. Each side tells the
other how far ahead it is, and the Wii adds a frame's worth. The PC's inputs are then here a frame earlier, which saves
the Wii a frame of delay, and the PC corrects one frame more, which costs it next to nothing. To that player it is as 33 ms
more ping; the number they see stays as it is. Two consoles that both ask for it cancel out.

What a match starts with, from the ping alone:

| Ping | `fits` 1 (most 1v1) | `fits` 0 (doubles, heavy 1v1) |
| --- | --- | --- |
| 20 ms | 1 | 1 |
| 40-60 ms | 1 | 1, other side ahead |
| 80-100 ms | 1, other side ahead | 2, other side ahead |
| 120 ms | 2, other side ahead | 3, other side ahead |
| 150 ms | 3, other side ahead | 4, other side ahead |

What a console did with the delay that followed the match, measured at 40 ms on a real one, desyncs none (by the rule
above, the 80 and 100 ms matches would mostly have settled at 2 and 3):

| | Pictures a second | Delay, with the other side a frame ahead |
| --- | --- | --- |
| 1v1, 16 of the heaviest stages | 59.6-60.0 | 1-3 |
| 2v2, light and heavy stages | 59.4-60.1 | 2-4 |
| 1v1 at 80 and 100 ms | 59.9 | 3-4 |

Four fighters leave no time for a frame played again (a new one takes 10-12 ms, the same again 7-8), so in doubles the
delay covers nearly the whole way. The first four seconds can lose more pictures, while the clocks come together: two
matches had 58.2 and 58.5 over all, with 4 and 1 late after that.

Six is the most. A match without rollback waits for every input, so its delay covers the whole way with a frame to spare
(`include/wii/delay.h`).

The player's input is sent from the match's first frame on, the game's frame 120, as on the PC. The game reads it from GO on,
its frame 214. Until 2027-01-01 the console sent nothing pressed up to its frame 240, and the first 26 frames of every fight
(0.43 s) took no input.

**A console that can't keep up says so.** The PCs slow down for a player whose game falls behind, to bring the clocks
together. They took a Wii for one at every match, and two of them and a Wii could then hold each other at half speed.
The state message now has `behind`, which is true only while a new frame alone takes the console longer than a refresh.

From pad read to picture, in Dolphin with its video output emulated: Project+ alone 62.4 ms (48.6 to 65.3, it drifts),
with the lag codes 32.6 ms, always the same. Online at delay 1 about 49 ms, at delay 2 about 66 ms.

The codes are for a game on SD. With the USB loader there is no room left for them among Project+'s own, and the lag is
the stock one.

## The four cards

| | Less input lag | Project+'s own lag |
| --- | --- | --- |
| Brawl Online | `BrawlOnline-Wii.zip` | `BrawlOnline-Wii-Stock-Lag.zip` |
| Offline only | `website/wii/PPlus-Wii-Less-Lag.zip`: Project+'s `RSBE01.GCT` with the codes | Project+'s own download |

The two zips differ only in `lag.bin`, how the app's Less input lag switch starts, so both get the same updates and
either can be unzipped over the other.

**From the launcher** (the Wii page) any of the four is made in a folder or on a card, signed in already, with the player's
skins, stages and music unless Include customization is off. Project+'s files come from the PC card, which has all of the Wii
release's but 14: those (2.6 MB) are read out of Project+'s own zip on GitHub. Each
skin is a costume slot of its own after Project+'s, as on the PC, or has the place of the costume the player put it in
(below). A Zelda or Sheik over 1.05 MiB packed plays offline only on a card with Brawl Online (in a costume's place it is left
out and named): they load a costume during a match, and the rollback leaves no more room than that (`WII_MATCH_STORED`; keep
it with `Costume` in `rb_mem.cpp`). A card that is not FAT32 gets a warning before
anything is written (`wrong_format`): cards over 32 GB are sold as exFAT, which a Wii can't read. Making the card
again changes only the files that differ, so switching between the four takes a second or two. Subspace saves and the
settings of Project+'s launcher that are on the card stay (`KEPT` in `card.rs`), and so does everything that isn't
Project+'s; its other files are put back to the release's.

**Skins in slots of their own** (`library_setup.rs console_files`). Until 2027-01-01 every skin took the place of a costume on a
Wii, whatever it was on the PC. The slots themselves are files of Project+'s (its costume lists, the portraits, the stock
icons: skins-library.md §3), so a card without Brawl Online needs nothing else. Online no other player may get the number
of a slot they don't have. A PC's Dolphin tells the plugin of the slots; here the launcher writes them on the card:

- `pf/plugins/bo-skins.bin`: "BOSK", how many, and the plugin's own map entries (`ppom.h SkinSlot`): which of Project+'s
  costumes each slot stands for, and whether it may show online. Read once, on the menu (`skins.cpp readCard`).
- `Fit<Name>$E001E0<slot>.pac`: the skin again, under the name the match loads it by. So a skin takes its size twice.
- `pf/plugins/skins/<kind><slot>.brres`: its battle portrait and stock icon, at most 6 KB, read at the match's setup.

The launcher looks into the plugin it is about to write (`card.rs knows_slots`): one from before this has no
`bo-skins.bin` in it, would lock in with the slot's own number, and gets the skins in costumes' places as before. The
map goes when the card is made without skins. Two players with the same skin still see it only on PCs (§8.1).
Test: `test_wii_online.py::test_wii_own_skin`.

**A plugin needs its archive flag.** Project+ finds `pf/plugins/*.rel` with a search that passes over files without FAT's
archive flag, and then starts as plain Project+ without a word (PLAY ONLINE, "Discontinued"). Windows' own unpacking and
7-Zip leave the flag off unless the zip was made on DOS and has it, so `release.py` writes the zips that way. For cards
that were made before, the launcher writes such a file anew and the app sets the flag when it has verified the plugin.
By hand: `attrib +A "E:\Project+\pf\plugins\PPOnline.rel"`.

**Other mods' plugins move out of the way.** Project+ loads every plugin in that folder, and some crash the game beside
ours (Training Mode's does). Make SD card moves each one that is neither Project+ 3.2.1's nor ours to `pf/plugins/Old`, which the
game doesn't search, with a `README.txt` that says why. Cards without Brawl Online keep theirs where they are.
The app does the same each time it looks at the card (`plugins.h`), for cards made by hand: Project+ 3.2.0 had a
`Physics.rel` that 3.2.1 took out, and 3.2.1 unpacked over a 3.2.0 card leaves it there. The game then lands an air dodge
of one frame sooner than the opponent's does, and the match ends as a desync (bug #1259).

## The app's start

Home shows as soon as the card has been looked at; nothing there waits for the server. In Dolphin with an SD slot as slow
as we think a console's is (0.7 ms a command, 10 MB/s): 3.6 s the first time, 1.4 s after that, where it was 25 s.

- **The work runs behind the opening** (`main.cpp`, `Startup`), in a thread that goes before the drawing. The opening
  lasts as long as the work does, 1 to 3.2 seconds. Only that thread uses the card until it is done.
- **Files are read again only when they changed** (`known.h`). `checked.bin` in the app's folder has the answers (hashes, the
  plugin's signature) by the file's size and time of change. Options > Updates forgets them and reads everything.
- **The network starts first of all, and only once its link is up** (`connection.h`, `link`). libogc's `net_init` asks for the
  link but goes on while it is still coming up (1), waits 10 seconds for an address that can't come and fails; with our
  own pause that was 15 seconds of Connecting, most of the old start.
- **The update check runs behind home** (`updates.h`) and only reads the feed. Something newer is then installed in
  front, with the usual screens. Play waits for a check under way, at most 5 seconds, not when offline, and B skips it.

`apps/brawl-wii-check/start.txt` on the card says how long each step of the last start took, in milliseconds. Read it when
a start is slow: a console's SD slot and network can't be measured in Dolphin.

## The first screen

The game starts on the main menu (VERSUS, SOLO, PLAY ONLINE, ...). Project+'s own boot goes to the Versus character
select, the PC's to the ONLINE page, which the launcher's Play is for. A Wii takes the PC's way past the title
(`boot_menu.cpp`) and leaves out its last step. The network, the sign-in and chat begin on any page of the main menu, so
they are under way before PLAY ONLINE is picked.

## The console's network in the game

The app closes the network and reloads IOS before it starts the game, so the game begins without one. Brawl starts it
only in its Wi-Fi login (`0x8014b364`: `SOInit`, `SOStartupEx`), which the online pages skip. Until 2026-12-27 nothing
else did: some consoles had a network anyway, on others the app was Online and the game never reached the server.

Now `network.cpp` starts it at the main menu, as `SOStartupEx` and libogc do: it asks how the link is
(`/dev/net/ncd/manage` ioctlv 7) for as long as that is "still coming up" (1), then `/dev/net/kd/request` ioctl 6, then
`/dev/net/ip/top` ioctl 0x1f, then it waits for an address. A console that has an address already is left alone. If it
fails it takes the start back (ioctls 0x20 and 7) and tries again after 5 seconds, and the online pages say
`Check Wii internet (error ...)` with IOS's answer. The first version didn't ask for the link, and a console on a USB
Ethernet adapter stayed offline.

**Wi-Fi can take a minute.** The same console joined the same Wi-Fi in 2 seconds in most runs, in 25 in one, and in
another ioctl 6 answered -33 after 27 seconds (IOS stopped waiting) and the next start worked after 24 more. So a first
-33 is not told and the next start follows after 1 second. The threads that connect wait for as long as the start takes
(`waitForNetwork`): with a limit of 10 seconds they failed, paused (the match's socket for 30 seconds) and came back
long after the network did. Time limits for the server count from when the network is there. `PPR_PLAIN_WII_TIMEOUTS=n`
makes the stand-in's first n starts end like that (`test_wii_wifi_slow_to_join`).

**A LAN adapter in the wrong USB port.** On some consoles the app is Online through a USB LAN adapter and the game says
error -33. There the link is up (`link 3` in `bo-net.txt`), and IOS refuses ioctl 6 within the first second. The adapter
in the other USB port worked for both who said they tried it (bug report #1249, @samate), and Wi-Fi did too. Project+'s
own launcher gives the same error, so it is not what the app changes in the loader. Why the port matters is not known.
With a wired link the line says `Try the LAN adapter in the other USB port (error -33).`

A search always leaves from the same port (43323; the permanent connection 43324). A server that heard a request goes on
answering it for up to 30 seconds, also when whoever asked has given up, and ENet takes an answer to another request for
a refusal. A search soon after one that was given up ended with "Can't reach the server." at once, and left the next one
the same. `enet_answer.h` drops those before ENet sees them.

Our sockets are made not to wait once, with `SOFcntl` (`so_nowait.h`), as Brawl makes its own. IOS 36 v1042, the one from
2008 that a console can still have, refuses a send with the don't-wait flag (4) on it: -63 for every packet, with the
address, the lookup and the socket all fine. Newer ones take the flag, and so does Dolphin; the stand-in refuses it
(`Socket.cpp`). A send's arguments are 40 bytes, as in Brawl. In `bo-net.txt`: `mm flags` 4 means the console wouldn't
set the socket, `mm send` / `mm receive` are IOS's errors (0 is none).

Nobody can look into a console, so each step's answer is kept (`netNote`) and written to the card from the menu:
`Project+/pf/plugins/bo-net.txt`, one line per step (about seconds, step, value in hex). `link`: 1 coming up, 2 none,
3 wired, 4 Wi-Fi down, 5 Wi-Fi. `mm`: Link64 in `mmlink.h`. "Can't reach the server." ends in `(link/start/name lookup)`,
the lookup 99 when it never got that far.

Dolphin's network is always there, which hid this. The harness's stand-in (`PPR_PLAIN_WII`) now has no address and no
sockets until a program has started them (`Top.cpp`, `PlainWiiNetwork`), and its link takes 3 seconds to come up from
when it is first asked about. The local builds don't look the server up by name; a release build does, so run one of
those too after a change here (an account that doesn't exist is refused, and `bo-net.txt` shows how far it got).

## The network thread

A worker thread (`dwc_udp.cpp`, `Transport::step` in `udp.h`) hands our packets to IOS and takes in the opponent's, then
sleeps 1 ms. Every call to IOS takes real time on a console and next to none in Dolphin. Measured on a Wii over Wi-Fi, in
the menu, with small packets: about 2 ms to send one (17 at worst), 0.3 to 0.8 ms to take one in, 0.25 ms to hear that
there is none. What a big packet costs there has not been measured. So:

- **Few and small packets in a match** (`link.cpp`). A new input is sent once, with the unanswered ones before it, and
  again only after 40 ms without an answer. Inputs are packed as GekkoLib does it (what changed since the frame before,
  as runs). Answers go out every 30 ms at most, a checksum every eighth frame, the lobby's state four times a second once
  the fight runs. Unpacked and every 8 ms, the inputs were 300 to 1,000 kbit/s, and more the later the answers came: a
  delay that feeds itself.
- **One packet a frame to each player** (`Transport::merge` in `udp.h`). An answer waits for the next input and goes in
  the same datagram with it and the checksum, the way the PCs do it among themselves (`"gb"` in the state message, `'B'`
  packets, `PeerData.h`). In doubles there are three players to write to: with a packet for each message the thread was
  busy nine tenths of the time and fell behind.
- **The setup before a match is paced by its size** (`Pace` in `lobby.h`, for 1v1 and rooms). The message has every
  task's name in it, 3 to 4 KB. Twenty a second were 600 kbit/s while the match loads, and the ping measured then
  decides the input delay. What is new goes out twice at once, then the same again at 64 kbit/s or every 150 ms.
- **It goes in pieces that add up over several copies.** It takes up to nine, and a console's Wi-Fi loses some of a
  burst. A copy of the same text keeps its number and starts one piece further on, as on the PC, and two pieces go every
  5 ms. When each copy had its own number, one had to arrive whole. The start then waited 4 seconds, gave up, and Brawl
  played the seconds it had lost at full speed: a countdown that races, then "Connection ended".
- **The start waits up to 60 seconds** (`StartMs` in `staging.cpp`), as the PC does, or 7.2 when nothing at all comes from
  the opponent.
- **It runs before the game's thread** (priority 12, the game has 16). Behind it, it only gets what the game leaves of a
  frame, and that can be nothing.
- **One pass takes up to four packets each way.** With one, packets queue up as soon as there are fewer passes than
  packets.
- **It answers pings by itself, and times ours** (`Transport::timed` in `udp.h`). Both players' input delay comes from the
  ping before the match. The game's thread answered until 2026-12-31, and it stands still while it loads: in two of the
  first three games on the server the PC took a ping of 66 to 70 ms for 150 to 160, two or three frames of delay too many for the
  whole game. It reads on when the game takes nothing, too: what the other side repeats by
  itself is dropped then, inputs and one-time messages wait.

A delay that builds up in our own network code looks like this: a high ping in the match only, deep rollbacks and many
waits, with a normal ping before the match.

## Loading into a match

Two things made a match take much longer to start here than between two PCs (found 2026-12-31):

- **Both sides load at the same time.** The host's init block, which only says the stage's variant, comes from a PC once
  the PC is in the match. A joining Wii used to stay in the waiting room (or at the character select) until it had it,
  and began to load only then. Now it loads as soon as the setup is agreed and takes the block where the stage needs it
  (`takeInit` in `staging.cpp`): before the stage's file if the variant chooses the file, else at the stage's
  construction. It is held against the setup as it was when the load began: the game changes its own on the way.
- **A stage's file goes to an address on a cache line** (`pponline_pinFile`). The game's card code reads straight to such
  an address, and 512 bytes at a time to any other. The memory a stage asks for besides its file (`+0x24` in its
  `stageinfo` file) decides the address, and Pokemon Stadium 2 is the only stage of P+ 3.2.1 that asks for an uneven
  number, `0x209767`. Its file took about 3 seconds instead of 0.2, and every match reads it twice.

Measured with a stand-in whose card costs 0.7 ms a read and 10 MB/s, the Wii joining a PC on Pokemon Stadium 2, from
"match found" to the fight: 13.6 seconds before, 7.3 after, one match each. A real console's card has not been measured
with this. A mod whose stages ask for uneven numbers gains the same.

## How a match ran

`bo-net.txt` (above) starts with a line for each of the last two matches, written from the menu after the match:
`match` and twenty-four values in hex (19 to 24 are the console's own speed, 0 without rollback).

1. new frames
2. milliseconds since the match opened (frames * 1000 / this = frames per second)
3. waits for the opponent's input
4. milliseconds spent in those waits
5. rollbacks
6. guessed frames
7. microseconds of a frame (high half), of a frame played again (low half)
8. microseconds of a save (high half), of a restore (low half)
9. our input delay in frames (high half), the ping in milliseconds (low half)
10. hitches (high half), why there was no rollback (low half, 0 with rollback)
11. packets sent (high half), received (low half)
12. microseconds to send one: average (high half), longest (low half)
13. bytes sent
14. microseconds to take one in, average (high half)
15. passes of the network thread (high half), those that took in four packets or more (low half)
16. the longest time between two passes, in milliseconds
17. the input delay during the match, a byte each: at the start, at the end, times it went up, times it went down
18. pictures that came late because of an input
19. MB/s of reading the first memory: before the L2 cache's features came on (high half), after (low half)
20. the same of the second memory
21. tenths of a microsecond to copy a page by the CPU: saved (high half), put back (low half)
22. the same by DMA
23. why not by DMA (0: it is right, 1: no locked cache, else what came out wrong)
24. 1 if pages are copied by DMA

`plugins/bo-norb.bin` on the card leaves the rollback module out, and with it the L2 cache's features and the DMA.

## Replays

Every online game is kept as a `.brep` in `Brawl Online Replays` on the SD card, named and built as the PC client's
(docs/design/replays.md): the same game id, setup and inputs, so it plays back in the launcher once copied into its
replay folder. Off: the app's Preferences, Save Replays (`plugins/bo-noreplay.bin` on the card). Not with the game on USB
(its driver drops writes). `source/wii/replay_tape.cpp` is the format, `replay.cpp` the
console's side; both are in the plugin (the heap of the two blocks has 4 KB to spare).

- **In the match** only the pads of a frame that is final are looked at, once: never a guessed frame, nor one played again
  (`replayPads` in `rb_match.inc`, `mesh_game.cpp` and `staging.cpp`). A pad is compared with the one before as sixteen
  words and only the bytes that changed are kept, 6 bytes a frame for two players (12 real games). No file, no
  compression and no checksum of its own; the state's checksums are the ones made for the opponent anyway.
- **The memory** is one block of the Network heap, taken when both sides have loaded: up to 257 KB for two players and
  about 500 KB for four, always leaving 128 KB. 8 minutes fit. When it is full the replay ends there (`complete` false).
- **Offline games** (2027-01-01, bug report #1278) are kept too: every match of the game's own Versus and Special Versus
  (not P+'s All-Star), with "Offline" in its name and P1 to P4 for its players (docs/design/replays.md, "Offline games").
  The game runs as it does without them, also when it is late: a frame of the file is one of the game's own steps
  (`hkStep` and `hkStepEnd` in `online.cpp`, `offline_replay.inc`), of which a late console does several for one picture. No account is
  needed. The same memory, switch and limits as an online game's.
- **After the match**, once it has left the screen, a thread below the game's priority turns it into the file and writes it in
  pieces of 16 KB, giving the game's own reads their turn in between. If it is still writing when the next match begins,
  that match goes without a replay instead of waiting.
- **What it cost** is in the file: `ENDG`, `recorder`: `ns` a frame on average, `nsMost` for the longest one, `kb` of
  memory, and the milliseconds and KB of the file written before it.
- **What a PC's file has and this one has not:** checksums only of every eighth frame (`sums_every` in `SETP`, playback
  compares those; launchers before 2026-12-30 play the file too, but say it desynced at 0:00), no fighter memory (`FTRM`),
  no opponent's account id in Direct and Unranked (a console is told their name and code only), a start time without a time
  zone, as the console's clock has none.

## Bug reports

**From the app**: Report a problem, below Options on the home screen and in Options (`wii/app/report.h`): what kind of
problem, a few words if the player wants, and it is sent to the same place as the launcher's reports, with the console's logs and the last replay. Signed in, it
comes with the player's account: a console has no session, so it sends the account's play key (`uid` and `playKey` of
`POST /v1/bug-reports`; a server that doesn't know them keeps the report without an account). The key is in no file of the
zip. By hand: the same files on the card.

**The crash itself is in the text** (`excerpt` in `report_zip.h`): the zip goes over a second connection, and until app 5 a
failed one lost everything but the player's words (bug report #1301: the text came, nothing of the zip). "The game crashed
or froze" now takes the log's first line along, and the crash with its addresses, or where the game stood still; without
either, the last fight. A log that ends at "fight on stage" is a console that stopped altogether. The zip is tried four
times, three seconds apart, B gives up. Checked with the app in Dolphin against a server that cuts off the first two; not
yet on a real Wii.

| In the zip | On the card | What |
| --- | --- | --- |
| `game-1.txt` ... `game-4.txt` | `logs/` in the app's folder | the game's log of its last four runs, the newest first |
| `game.txt` | `Project+/pf/plugins/bo-log.txt` | the run since the app started, if there is one |
| `bo-net.txt` | `Project+/pf/plugins/bo-net.txt` | the steps to the server and the last two matches (above) |
| `start.txt` | the app's folder | the app's own start |
| `channel.txt` | - | how adding the Wii Menu channel went |
| `card.txt` | - | the console (below), versions, options, drives, free space, the plugin folder |
| `loader.txt` | `sd:/debug.txt`, then the app's folder | what Project+'s loader did, after a start that failed twice (below) |
| `loader.cfg` | `Project+/launcher` | the loader's settings: cIOS, USB port |
| `last-game.brep` | `Brawl Online Replays` | the newest replay, up to 1 MB |

**The console** in card.txt (`wii/app/console_info.h`): Wii or Wii U, the Wii Menu's version, region, boot2, Homebrew Channel; cable,
480p, 4:3 or 16:9; controllers; every IOS with its version, and for each cIOS whose files it is made of ("249 v21010, 24
files, 19 of them IOS 56's": the base, which a version doesn't tell); what is in which USB port (`usb_ports.h`, read from the
USB controllers; the numbers are the loader's). No serial number, name or address. Tests: `tools/wii/test_usb_ports.py`; the
rest in Dolphin, which has no USB controllers. Not yet seen from a real Wii.

**A Play that stays black** leaves no game log. The app writes down each Play (`play.txt`), and its next start looks whether the
game left a log: card.txt's "last Play:" has the loader's arguments and "the game came up" or "no log from the game". After
the latter the next Play has `-debug=1`: Project+'s loader then writes each step to `sd:/debug.txt`, which goes into the report
as `loader.txt`. Every second start only, in case it is the log that fails. Not with Project+ on USB.

**The game's log** (`source/wii/game_log.cpp`) is text, a line per event with the seconds since the start: scenes with the
free memory of four heaps, each fight's stage, fighters, opponent and how it ran, every step of the network, what the
ONLINE page says is wrong. A match has no card access from it: a line is put in memory (8 KB: the first 2 KB stay, of the rest the
newest 6), and a thread of its own writes the file from the menus and once as a fight starts, never during one. At most
about 10 KB a file, one file, at least four seconds apart.

- **How a match ran** is written as it ends, in every mode: frames, rollbacks, waits, desyncs and how it ended; what a new
  frame, a frame played again, a save and a restore cost (microseconds), with the input delay, the ping, the frames played
  again that fit in one refresh (`fits`) and the delay the match asked for (`asks`); late pictures, hitches, why there was no
  rollback (0 with it) and the rollbacks by depth, 0 first. About 350 bytes a match.
- **A desync** has more: the frame, both checksums, and the console's own state of that frame (random numbers; each fighter's
  damage, position and action, in hex as they are in memory). The same match's replay played back on a PC gives the PC's state
  of the frame: the value that differs is where to look. Only when the console saw it first: often the PC does and ends the
  match, and the log has `failed 6` (the opponent gone) instead. The PC's replay then has both checksums.
- **A crash** is written before Brawl's own crash screen: where, who called it, registers, and where the modules were
  (the screen comes up to 6 seconds later than it did). The app then says so on its first screen. One with interrupts off too, in
  an interrupt's handler or rollback's own trap, where nobody may sleep: the thread that was running then goes on with the crash
  on a stack of its own (`goOn`). Not written: a game on USB (its driver drops writes), and a console that stops altogether.
- **What it costs**, measured on a Wii: 0.3 microseconds a frame, and 39 KB of the StockResource heap, which has 85 KB free on a
  console (129 in Dolphin) and which a match doesn't touch.
- **A game that stands still** for 15 seconds is written with where its thread stands, and when it went on, if it does.
- An address in `PPOnlineMain.elf` is the log's minus where that module's code starts; `tick` in the log is
  `wii::gamelog::tick`, which gives the difference.

## Ranked

The rules are the server's and the PC client's; the console plays them with `ranked_play.cpp` (what is decided, no
hardware) and `net_ranked.cpp` (what that does to a match), in the rooms block.

- The set: characters (game 1 both at once, neither sees the other's), strikes and bans, the pick, as in a room's set
  (`set_play.cpp`).
- Reports: a console has no HTTPS, so each finished game, a player who left and the set's result go through mm
  (`docs/rooms-protocol.md`, "Accounts calls"). They wait in a queue and are sent again until they are answered. A
  console searches only once the server has answered one of these calls (it asks for the rank first); after 8 seconds
  without an answer it says "Ranked is not on the Wii yet." So a server that doesn't know `account-call` never pairs a
  console in Ranked, and Ranked opens by itself when mm has it.
- The ping check and the match quality check are the PC's, with its limits. Of a console that can't keep up, the time
  lost counts as its own, so the set can go against it.
- A desync: the PC can play a game again from its inputs, a console can't. The first one cancels the set for both.
- The character select shows the rating as a number, without the rank's picture.
- After the last strike the sequence goes back to the character select, which is left again for the match. A console reads
  that screen's files for about 0.6 s, and a scene left while one of its files is being read hands the next request the wrong
  file: game 1 hung while it loaded. `online_menu.cpp` (`cssReads`, `tickLeave`) leaves the screen once it is up and nothing
  is being read, in every mode; and where Ranked's match is set up by then, the stage select goes straight into it
  (`online_match.cpp`, `afterSelStage`), as Direct's does.

## Unplugging something from USB

Project+'s loader starts Brawl with a request to IOS still out: tell me when a USB device comes or goes
(`/dev/usb/ven`, asked at `0x80c87d04` in the loader). Unplugging a USB Ethernet adapter answers it. IOS writes its list
of devices to the loader's old buffer, and Brawl's IPC handler (`0x80211b24`) jumps to the callback in the old request,
an address in the loader's code, where the game has its own data by then: the exception screen. So:

- The app takes that request out of the loader before it runs it (`start.h`, `leaveUsbDevices`), when neither Brawl nor
  Project+ is on USB. `leaveControllers` does the same for `/dev/usb/hid`.
- With something on USB the loader needs the request to find the drive. There the game's handler leaves alone every answer
  to a request that Brawl didn't make (`ipc_guard.cpp`), and logs it: `[BO-Wii] answer to a request of another program`.
  IOS still writes its list (up to 384 bytes) into the old buffer.

Project+ started from its own launcher has neither.

## Project+ on a USB drive

**Experimental: everything on one FAT32 USB drive, no SD card** (app 4): `apps`, `Project+` and Brawl. Project+'s own loader
reads Project+ from the SD card only. Seimy's USB build of it is the same file but for 256 bytes, so the app makes it from the
drive's `apps/project+/loader.dol` as `apps/brawl-wii-check/loader.dol` (`usb_only.h`), and then puts the USB reader's codes
in place as `Project+/RSBE01.GCT` (`game.h`). Both are checked by hash, and are made again when they are missing or damaged. Any
of the downloads works, and Make SD card onto the drive.

- With Project+ on an SD card too, the SD card's is played, unless Options > Sources says USB.
- The same files copied to an SD card: the app puts Project+'s own loader and codes back.
- The game can't write to the drive: no replays, no `bo-log.txt`, and a sign-in in the game lasts until a restart (one in the app
  is kept). There is no room for the lag codes. Options leaves out Less input lag, and Preferences Save Replays.
- Seen on a real Wii: one start with these two files, put there by hand (Seimy, bug reports #1252 and #1254, 2027-01-01, app 3
  and game 3, Wii Lite, split .wbfs). No online match yet. Before that, builds up to December 19 stopped at a black screen:
  a read of the drive never came back while Brawl was read from it too. Dolphin can't show that.

Test: `tools/wii/test_usb_only.py`.

Brawl on a USB drive is looked for in the drive's first folder, `wbfs` and `games` (`media.h`): .wbfs or .iso, whole or
split, on FAT32. What is named after another game's disc ID, as USB loaders name them, is passed over unopened; with no
Brawl among the rest, that is opened too. Until app 4 the search ended after 512 entries of the drive, and a game's
folder takes about 5: with some 125 games before it, Brawl was not found and the app asked for the disc.

**Brawl's file has to have the disc ID in its name**, on USB as on SD. Project+'s loader gets "RSBE01" and looks in `wbfs` only:
`wbfs/RSBE01/RSBE01.wbfs`, `wbfs/<title> [RSBE01]/RSBE01.wbfs`, `wbfs/RSBE01_<title>/RSBE01.wbfs`, `wbfs/RSBE01.wbfs` or
`wbfs/<title> [RSBE01].wbfs` (.iso too), a second part beside it as `.wbf1`. Anything else, `wbfs/RSBE01/brawl.wbfs` say, it
doesn't find, and it ends without a word on a black screen (its log stops after `Disc_Init`, with no `Boot Game:`). Up to app 4
only the SD card's name was checked (bug #1287); now Play is grey and the app says "Rename Brawl to
wbfs/RSBE01/RSBE01.wbfs on the USB drive." Test: `tools/wii/test_brawl_names.py`.

**A drive formatted as WBFS** (Wii Backup Manager, older USB loaders), the whole drive or one partition of it, has a table of games
in place of folders and files. Project+'s loader plays from one by itself, and up to app 4 only the app refused it ("The USB
drive is WBFS. It has to be FAT32."). Now it finds Brawl there (`wbfs_drive.h`): the game with the disc ID RSBE01, no name to get
right. Project+ stays on the SD card. The loader takes the drive's first WBFS partition (MBR, extended or GPT, after FAT32 and NTFS
ones too) and then looks nowhere else, so the app does the same: with Brawl as a file on a FAT32 partition beside it, it says
"Brawl has to be on the USB drive's WBFS partition." Test: `tools/wii/test_wbfs_drive.py`.

With USB or SD picked in Options > Sources and no Brawl to play there, the home screen says which it is: none in `wbfs`, a
Brawl of another region, or a file named as Brawl that can't be read (a compressed image, say). Up to app 4 each was "No Brawl
on the USB drive.", and so was a drive that wasn't mounted (bug #1284). card.txt has the lines "Brawl on SD:" and "Brawl on
USB:": copies, entries read, games passed over for their name, where the first Brawl is, and the first file that can't be read.

The drive is mounted at the app's start, and looked for again while the home screen is open and it isn't there
(`usb_drive.h`): each new set of USB devices gets five looks, two seconds apart. IOS lists its USB devices a moment after it
is asked and libogc doesn't wait for that, and a hard disk may still be spinning up; up to app 4 a drive missed at the start
stayed missing (bug #1269). libfat takes FAT behind an MBR only. What else is on the drive is read from its first
sectors (`usb_format.h`), and the app says it: "The USB drive is NTFS. It has to be FAT32." Windows formats a 1 TB disk
as NTFS or exFAT.

A drive can also be mounted and then not answer while its folders are read, each such read taking seconds (bug #1298: 17 seconds
for 13 entries, on a stick whose Brawl had been found whole before). Then the app lets go of it, opens it anew and reads it once more,
once for each set of devices. If that fails too it says "Part of the USB drive can't be read. Try another USB drive.", and the line
"Brawl on USB:" ends with "no answer about" and the first such folder. With Sources on Auto and no Brawl found, app 5 said "Disc
selected. Insert the Brawl disc." whatever was wrong with the drive; "Disc selected" is now only for a picked disc.

card.txt in a report has a line "USB drive:" with the state, the format and the devices' IDs, and "USB ports:" what is in which.

**"Waiting for USB devices: 20 sec left"** is Project+'s loader (USB Loader GX), after Play. It starts on IOS 58, as the app,
which sees a drive in either USB port. Then it goes on with cIOS 249, or 250, 222, 223, 245 to 248, whichever is there first,
and opens port 0 only (`USBPort = 0` in Project+'s `launcher/loader.cfg`). So a drive in the other port is "USB US" in the app
and not there for the loader, and the game doesn't start: try the other port (bug report #1281). `-usbport=2` would open both,
but then the loader waits the whole 20 seconds unless there is a drive in each.

**Brawl on USB or SD needs a cIOS**, d2x in slot 249 as a rule: the loader gives it the drive in the disc's place, which no IOS of
Nintendo's can do. Without one it says nothing, the screen goes black and the game doesn't start. The app says so on the home screen
(`usb_ios.h`: "Brawl can't start from USB without cIOS 249 (d2x). Use the disc.") and leaves Play on.
With Sources on Auto and the disc in the Wii, Play takes the disc then (bug #1294). card.txt has a line "cIOS:" for
each of slots 200 to 255; v65280 is an empty one of Nintendo's. A cIOS that is there can still be too old,
or on the wrong base, for the drive: that looks the same.

## Brawl's Wi-Fi code without a login

Nobody logs in to Nintendo's servers, so two objects of Brawl's Wi-Fi code are never made: the player data
(`0x805a03a8`) and the connection (`0x805a0434`). The online menus still call that code. Dolphin answers a load through a
null pointer with 0 and drops a store, so a PC doesn't notice, while a console stops with "Instruction at ... attempted
to access invalid address ...". A name tag and a character on an online character select did that (`0x80145b88`).

On a console `wifi_null.cpp` does as Dolphin does, for that code and addresses below `0x8000` only, from the OS's
handler for data faults. Each place is logged once: `[BO-Wii] no Wi-Fi object at ...`. A crash anywhere else still shows
the exception screen. The harness's stand-in stopped at the same instruction as a real console.

The first version of this did nothing on a real console: it only took faults reported as "no translation" (DSISR
`0x40000000`), as Dolphin reports them. Project+'s loader leaves T set in all segment registers, and then a console reports
"direct-store segment" (`0x04000000`). The stand-in now starts and reports that way too (`HLE.cpp`, `MMU.cpp`). The one
function that is known to be reached (`0x80145b88`) also has a null check of its own (`netmenu.cpp`), without a fault.

## Signing in

A card made by the launcher is signed in already, and so is a zip from brawlonline.net/wii when the visitor logs in there
(optional). The page fetches the plain zip and the account and puts `bo-player.bin` into the zip in the browser
(`website/wii/account.js`), so no zip with a play key is ever on a server.

Else a player signs in once, in the app or in the game, and the play key is kept in
`Project+/pf/plugins/bo-player.bin` on the card. Whoever has the card can play as that account until its play key
changes, as with a PC's `user.json`.

**A wrong date on the console** is no obstacle (since 2027-01-01). The server's certificate is valid for three months, and
until then a Wii with another date got no updates, no sign-in in the app and no bug report out, while the game itself
played online (it has no HTTPS). When a connection fails on the certificate's dates, the app asks the server for the time
over plain HTTP and tries once more (`wii/app/clock.h`). The console's own date is not changed.

The app does it over HTTPS (BearSSL, certificates pinned to public roots in `roots.c`), in one of two ways:

- **On this Wii**: the email and password of a Brawl Online account. The password is not kept.
- **With a code**: the TV shows a QR code and 6 digits for brawlonline.net/wii/signin (`website/wii/signin/`), where the
  player logs in and presses Sign in. The Wii (`signin.h`, `code`) gets the digits and a secret of its own from
  `POST /v1/auth/wii/start`, and asks `POST /v1/auth/wii/poll` with the secret every 3 seconds until the page's
  `POST /v1/auth/wii/approve` names an account (`accounts::wii_signin`). Nothing is typed on the Wii, and the digits
  alone bring no profile. A code lasts 10 minutes, then the next one shows by itself, for half an hour. The codes are
  rows of `wii_signins` (`common::wii_signin`).

**In the game**, A on an online mode opens a box with the same QR code and digits (`chat_ui.cpp`, `signin`), and the
modes open as soon as the player pressed Sign in on the website. The game has no HTTPS, so the code and the account come
over the connection it plays with (`wii-signin`, docs/rooms-protocol.md): the Wii sends an X25519 key made for this
sign-in, and mm seals the account to it (XChaCha20-Poly1305, chat's functions), so the play key isn't readable on the
way.

The game writes `bo-player.bin` itself (`player.cpp`, `saveProfile`), so the next start is signed in too. From USB it
can't: the USB reader drops the game's writes. The box then says that the sign-in lasts until a restart; signing in with
the app keeps it.

mm, accounts and the website go out before a Wii release that uses them.

**The same account in another place.** Logging in to a launcher or the website changes nothing on a Wii: the play key
stays the same (only a new password, a ban or `pp-admin user rotate-play-key` ends it). A PC's *game* with that account
takes the server's one online connection, and a Wii that is in a room leaves it. The Wii then waits, still signed in, or
the two would take it from each other for good. It takes the connection back without a restart when its player makes or
joins a room or starts a search, and by itself while a Ranked set's reports are waiting (`rooms.cpp`, `resume`).

A launcher open on a PC with the same account plays no notification sounds while the Wii is online (`wii` in
docs/social-protocol.md §3; needs mm, accounts and a launcher with it).

## Chat

The PC client's chat window is not on the Wii: a TV picture has no room for it (`chat_ui.cpp`).

- What is said shows by itself for 5 seconds, longer for a longer line, and is gone. On the character select it is at the
  bottom right, over the slots of players 3 and 4; in a match at the top left, beside the timer. The time only runs while
  the line can be seen, so what is said while a stage loads shows once it has.
- The D-pad opens quick chat in the same bottom right corner (`docs/design/quick-chat.md`). A small D-pad there says that
  it can be used.
- X with quick chat open: the keyboard, with the last lines above its keys. R there: ignore or report a player.
- Lines of an ignored player are left out.

Pictures without a server: a build with `WII_CHAT_DEMO=1` has a made-up player "bob" on the offline character select.

## The ping in a match

`Ping: N` at the top left during an online match, small and cyan (`match_hud.cpp`, `drawPing`). On a PC the client draws
that line over the picture, which a console can't. A new number every second: the round trip the console measures
all through the match, plus one frame, for the PC's number has a frame of polling in it. With 3 or 4 players it is the slowest connection's.
It starts 56 of 640 units from the side: a tube TV that hides more than that cuts the word, not the number.
Off: the app's Preferences, Show Ping (`plugins/bo-noping.bin` on the card).

## Preferences

Options > Preferences in the app (`wii/app/preferences.h`) is one scrolling list of what the PC's launcher has in Settings and
a console can have too. They are kept on the card and read by the game once, at its main menu: a change counts from the next Play.

| Row | The launcher's | Kept in | In the game |
| --- | --- | --- | --- |
| Pause Behavior | the same | `bo-prefs.bin` hold | `LOCAL.codes` bit 2; below |
| Results Screen | the same | results | `LOCAL.codes` bit 3 (docs/game-code.md, Results screen) |
| Waiting Room, CPU Character | the same | cpu, cpuKind | `SKINS.roomCpu`, `roomCpuKind` (`training_room.cpp`) |
| Chat | Disable Chat | noChat | the chat's block is not loaded, and the server is told: nobody's lines come |
| Ranked Opponent's Name | Ranked Opponent: Blind | blind | "????" in the lines and on the stage select, "[Hidden]" under the damage. The replay has the name |
| Show Ping | - | `bo-noping.bin` | `match_hud.cpp` |
| Save Replays | the same | `bo-noreplay.bin` | `replay.cpp` |
| Potato Mode | the same | potato | `LOCAL.potato` (`potato.cpp`) |
| Screen Shake, Red Flash on Missed L-Cancel | the same | noShake, redFlash | `LOCAL.codes` bits 0 and 1 |

- `plugins/bo-prefs.bin` is 32 bytes, `include/wii/prefs.h`, the same header for the app and the plugin. 0 is the default of every
  byte; a new setting takes the next spare one. Dolphin writes `LOCAL` and `SKINS` on a PC, `source/wii/prefs.cpp` here.
- Hold is Project+'s own "Hold Start to Pause" for a GameCube controller. That code is in the GameCube pads' read only, so a
  Classic Controller's or Wii Remote's START is held back by `prefs::holdStart`: 50 frames, and a tap goes on from a pause.
- The results screen can last half a minute, and no inputs come during it: once a match is decided the other players' pongs count
  as a sign of life (`Lobby::over`, `MeshRoom::over`), or the console took them for gone after 7.2 s. A room has its next game
  at once. The others are not told that this player is on the results screen, as a PC tells them.
- Less input lag is a row of Options itself (`lag.bin` in the app's folder): it is for offline play too.
- Left out: the input delay (the console picks it), and music on or off, which Brawl has itself (Options > Sound).
- Tests: `harness/tests/test_wii_preferences.py`.

## The room's tags

A room's ruleset, stage choice and host lines are on a dark panel at the left of the character select
(`room_bar.cpp`). On the PC the panel is under the characters. On the Wii it is over them, under the hand: at 4:3 the
grid nearly reaches the screen's edge, so the panel was behind Mario and Pikachu with its words on top of them. Those
two are now dark behind the panel at 4:3. At 16:9 the panel ends about where the grid starts.

A tube TV hides the sides of the picture, about 5% on each and often more. So on the Wii the tags and the room's buttons
stay 7% of the picture's width from its sides at 4:3 and 5% at 16:9 (`safe()` in `room_bar.cpp`; the PC has them nearer
the edge), and the chat 44 of 640 units (`chat_ui.cpp`). For comparison, Brawl's own LEAVE and player cards start 6% in at 4:3.
The players' names in a match are 12 lines higher than on the PC, right under the damage digits (`match_hud.cpp`): there
the bottom 5% hid them. With four players a long name at either end is narrowed to stay 44 units from the side too.

## 4:3

A Wii set to 4:3 (or Brawl's Options > Screen > Standard) has Brawl's own 4:3 menus. An online match is played with the 16:9
camera and screen setting on every machine, or a screen KO desyncs, and is then drawn for 4:3: "Standard's match looks like
Brawl's 4:3" in [game-code.md](game-code.md). On a PC, Dolphin says that the player is on Standard. On the Wii the match's setup
does (`drawForTv` in `online_match.cpp`), and after the match it takes that back with the camera and the setting. Until 2027-01-01
nobody did, and fighters and stage were the 16:9 picture squeezed into the 4:3 one.

Our own text in a match is placed in the 16:9 picture's space, whose sides are then past the screen's: `LocalAspect::across`
turns a place on the screen into one in it. The chat is drawn in the whole screen's space instead, as on the menus.

## The connection badge

Every screen of the app has Online (green), Connecting (amber) or Offline (red) at the top right. It says whether the Wii
reaches brawlonline.net: a thread (`wii/app/connection.h`) opens a connection there every 5 seconds and closes it, with
nothing sent, so the badge changes by itself within about 15 seconds. Offline can also mean that the site is down.

Only that thread starts the network and looks up the server's address. libogc's own waits have no useful end: without an
address from the router, one start takes 10 seconds and `if_config` makes 32 of them, and a socket's time limit
(`SO_RCVTIMEO`) can't be relied on. So everything else asks `online::address` (at most 15 seconds) and uses connections that never block
(`online::open`, `online::patient`).

## The Wii Menu channel

Options > Add to Wii Menu puts a Brawl Online channel in the Wii's own memory. It is a shortcut: it starts
`apps/brawl-wii-check/boot.dol` from the SD card, else from the USB drive, the way the Homebrew Channel does, and without one
it goes back to the Wii Menu. So the app's updates need nothing from it. The row is there while the Wii has no channel or an
older one; a channel that the player deleted is offered again, never added by itself.

`wii/channel/channel.wad` is built into the app (1.3 MB) and committed, because it hardly ever changes. After a change in
`wii/channel`, or to the opening's pictures (`wii/art/opening.bin`, the channel's too): raise `VERSION` in `build.py`, run
`build.sh`, copy its `channel.wad` there (`tools/wii/test_channel.py` fails without that). The title is Seimy's, `BOWI`, whose app adds theirs
(version 2) by itself: ours replaces it and there is only ever one.

Its music is the start of Project M's title theme in Project+'s version, 8 bars that go round: `sound.bns`, 429 KB for 15.6 seconds (stereo,
24 kHz), made by `sound.py`, which says where the cut is. The app is 3.2 MB with it, and no app over 4 MB can be downloaded
(`wire::Max`): the whole piece, 57 seconds, would not fit.

- **It is added before the Wii Remote and the network are up.** The app restarts for it (`-add-channel`). Seimy's Wii
  stopped twice in the Wii Remote's code after it was added with that running.
- **Its signature isn't Nintendo's.** IOS's check is switched off in memory, until IOS starts anew (`ios_access.h`). That needs
  the hardware access the Homebrew Channel gives. Should a restart lose it, `channel.add` on the card has the next start do it.
- **It needs IOS 58**, which came with Wii Menu 4.3: without it the Wii Menu would show a channel it can't start.
- **A broken banner would stop the Wii Menu**, on every start. The test reads each part back as the Wii Menu does. After a
  change, look at it in the real one: Dolphin runs it from a NAND with the Wii Menu and IOS 58 in it. Dolphin also checks signatures
  and can't have that switched off, so there adding it ends with `ticket -2011`.
- `channel.txt` in the app's folder says how the last try went, and is in a problem report.

Tried on 2027-01-01 in Dolphin with Wii Menu 4.3, its signature check off: adding it, over Seimy's too, the channel's page, Start, Play up
to Project+, and leaving. Not yet on a console.

## Updates

The app looks at `https://brawlonline.net/updates/launcher/latest-wii.yml` once, behind the home screen:

```
version: 0.2.80     the launcher release the plugin is from
app: 3              the app's number
game: 12            the plugin's number
```

and downloads `wii-app-<n>.bwc` or `wii-game-<n>.bwg` when its own number is lower. Both are signed (ECDSA P-256); the
app holds the public key (`release_key.h`) and refuses anything else, so neither the site nor the connection can put
code on a console.

**An update that can't be installed** (`install.h`) never stands between the player and Play: the app and plugin on the
card still are the ones that worked, home says why under Play, and the app's update failing doesn't hold up the plugin's.
Nor is it tried for ever: once a start, in two starts (`tried.bin`, written before each try), then only with Options >
Updates or for a newer number. A download that breaks off is tried three times a start. Whatever an earlier try left on
the card is replaced: the app before is kept once, as `previous.dol`, and `check-<n>.tmp` and `check-<n>.bak` are deleted.
Until 2026-12-30 a file already there refused every later update, and any failure disabled Play. A real Wii got there by
an app sent over Wi-Fi: it replaced the older one on the card and named the backup after itself, the name its own next
update needed. Test: `tools/wii/test_app_update.py`.

**Which releases a Wii needs.** Nobody has to decide. Every launcher release runs `tools/wii/release.py build`, which
builds the plugin and the app with the published version and number in them and compares the bytes with the published
files. The builds are reproducible (in one locale: make links the sources in its order, so `release.py` sets CI's), so equal bytes mean that nothing a console runs has changed, and nothing is
published. Otherwise the changed file gets the next number. A change under `wii/` alone starts the workflow by itself
and publishes only the app.

**A release for the Wii alone.** A push of main with a change to `game-code/` releases the launcher too. To send the Wii
something without that, push the branch `wii-release`: what the launcher's last release was built from (origin/main) plus
the Wii's commits picked from main. The agent board makes and pushes it (Ship > Wii alone > **Push Wii**), anew each time
and with what it shipped before. `.github/workflows/wii-push.yml` builds both files from it and publishes what changed, with
the next number and the `version` already published (`release.py build --wii-only`), so nobody is turned away who doesn't
have it yet. The launcher's next release builds the same bytes from main and publishes nothing for the Wii.
It can't carry a new `NETCODE_VERSION`, nor a change to how a match plays: a Wii with it and a PC without it would desync.
A server change the Wii's part needs goes out with main first.

mm holds a Wii to `latest-wii.yml`'s `version` and to nothing else (`server/crates/mm/src/versions.rs`), so consoles
aren't turned away after a launcher release that brought them nothing. `NETCODE_VERSION` is compiled into the plugin:
raising it always makes a new one.

The first release has the numbers 2: cards laid out by hand before it say 1, and take it.
The first release needs the repository secret `WII_SIGNING_KEY` (the PEM of the private key). Without it the workflow
warns and builds nothing. Losing the key means installed apps can't be updated any more: every player would have to
download the card's files again.

**A console that is behind** can still open the game and play offline. Online, mm refuses it ("Reopen Brawl Online to
update"), as it refuses a PC's older Dolphin: the app then updates when it is opened. So a skipped or failed update
never locks a player out of the game, only out of matches.

**What makes a new number:**

| Change | On a Wii |
| --- | --- |
| launcher, Dolphin, website, server | nothing |
| `game-code/` or what it includes of `core/`, only in code a PC compiles | nothing (the same bytes) |
| `game-code/`, in code both compile or behind `WII_NATIVE` | a new plugin; older ones are refused online |
| `NETCODE_VERSION` | a new plugin, always |
| `wii/app`, or a header of the plugin that it includes | a new app; nobody is refused for an older app |
| `launcher/src-tauri/crates/wii_card` | nothing: the launcher puts the published zip on the card |

**A card to try a commit first**: `tools/wii/try_card.py`, the board's buttons.

| | |
|---|---|
| `try_card.py staging` | main's build for the staging server, in the test bench's feed too (below): a Wii that has a bench build installs it by itself |
| `try_card.py production --ref COMMIT` | a player's build with the real servers and the player's account, made as the release makes it (`release.py build --test`) with the published version and numbers: the next release replaces it by itself. Needs the release key on this PC |
| `--deliver` | onto the SD card with Project+ on it in this PC; without one, over the network onto the last Wii seen, if it shows the Homebrew Channel. Without `--deliver` only a zip in `run/staging/wii/cards` |

Committed work only. An account belongs to a server: on a card that goes to staging the player's own waits in the app's
folder (`player.bin`) and comes back with the next production build. Unpacking a zip by hand doesn't do that: sign in again.

**Before the first release**, once, in this order:

1. `gh secret set WII_SIGNING_KEY < wii-release-key.pem`, on the repository that runs `wii.yml`.
2. `pp-release` and `pp-cdn-sync` from `server/deploy/sarahvps2` onto the server (`/usr/local/sbin`, root, 0755). No
   workflow installs them, and the old `pp-release` doesn't know `wii`: the publish job would fail.
3. A dry run of the branch, which builds the Wii's files with CI's own compiler image and publishes nothing (the branch
   has to be on GitHub): `gh workflow run client.yml --ref wii -f dry_run=true`. Its artifact `wii-dry-run` has the zips.
4. The push. `server.yml`, `website.yml` and `client.yml` start together, and the server's part has to be live for Ranked;
   no console has these files yet, so the order among them doesn't matter this once. Later, a server change that a new
   plugin needs goes out in a push before it.

## The test bench

A real Wii that takes its builds, its account and its matches from the staging server on the PC: the card goes in once,
and everything after that comes over the network. `tools/wii/bench.py` does all of it (staging has to run:
`python tools/staging/staging.py server up`).

| | |
|---|---|
| `bench.py up` | the server the app talks to (port 18443) and a matchmaker of its own (`server/target/debug/mm.exe`, UDP 43214, only for `publish --own-mm`) beside staging's, as a scheduled task; after a restart of the PC or a new build of mm, `down` and `up` again |
| `bench.py publish` | builds the app and the plugin in WSL (about half a minute) and puts what changed in the feed. The app on its home screen looks every 8 seconds and installs it without a button. The Wii plays through staging's matchmaker, so it finds the rooms and players of the PC and the Mac there. `--own-mm`: through the bench's own, which `match --twos` starts again for every run; a room made on staging is "not found" there, so publish without it afterwards |
| `bench.py play` | the app starts the game |
| `bench.py home` | from the game to the Homebrew Channel; `bench.py send` starts the app from there |
| `bench.py match --ping 120` | a match against a player on the PC with that connection (milliseconds, or a preset of `ppharness/netsim.py`), both played by the script; `--stay`: the Wii is played by hand. Prints how the match ran, and keeps the logs of the players on the PC with it: a PC that stands still for seconds (`loop watch`) looks like a console that lost its connection. `--trial 4,30`: goes back 4 frames every 30 though nothing was wrong, and says what that costs. `--ranked`: a whole Ranked set, found by the queue, with characters, strikes and bans, three games and the rating. `--stages 0x08,0x31`: a game on each of these stages, and what a frame costs there. `--twos --games 2`: doubles, with three players on the PC, or with `--stages` a game on each of those. `--force 1`: without rollback. While it measures it asks the console once a second only: more slows the console's network down |
| `play_replay.py X.brep --ping 25` | the console plays a replay's inputs in a real Direct match against a player on the PC with that connection, for filming a TV. Pick a game between two players whose port 1 is the one to see: the match then has the replay's random numbers and goes exactly as it did (not the first of its set: `--seed`, see the file's head). It starts from any menu of the game |
| `bench.py profile` | where the console's time goes, by function (`match --profile`: during the match, with who calls what in new frames and in those played again) |
| `bench.py shot out.png` | what the TV shows |
| `bench.py reports` | when the app's home screen stood there, the game's `bo-net.txt` and the log of its last run (`game.txt`), the app's folder on the card, and why an update was not installed |
| `bench.py card OUT` | the card's files, for a card without a bench build |
| `bench.py put DIR` | those files onto the card of a Wii that shows the Homebrew Channel (`wii/writer`), without taking the card out |

**From the bench to production and back.** Neither app takes the other's packages, so the card gets both files at once:
`bench.py home`, then `bench.py put DIR` with an unpacked `BrawlOnline-Wii.zip` (`release.py pack`), or for the way back
with what `bench.py card` made; then open the app in the Homebrew Channel. A player's build has no bench thread: from
there on `home`, `shot` and the others don't work, and for the way back the Homebrew Channel has to be opened on the
console. The writer removes the staging account; the player's own is kept on the card while the bench has it, and put back.

What differs from a released build is behind `BENCH` (`wii/app`) and `WII_BENCH` (`game-code`):

- the server's address, and the key and certificate its packages and HTTPS are checked with. They are the bench's own
  (`run/staging/wii/`), so a released app takes nothing from the bench and a bench app nothing from brawlonline.net. The
  update is otherwise the real one: same feed, packages, checks, installation and restart;
- numbers start at 1001;
- `source/wii/bench.cpp`: a thread in the plugin that listens on UDP 43326 and answers the staging PC's address only. It
  reads and writes memory, presses buttons and samples the program counter from an OS alarm. The harness speaks to it as
  it speaks to a Dolphin (`ppharness/wii_console.py`), so its test steps play a console too.

A crash doesn't end a bench build: it is kept with its callers, `match` prints it, and the bench goes on listening. Only a
crash inside the memory manager needs the game started again. `tools/wii/bench_try.py` runs a small C function on the
console from a script, to time something without a new build.

Built without the two, both files are the same bytes as before the bench existed. `release.py` takes both out of the
environment it builds in, and refuses to sign or publish an app or a plugin made for the bench.

## What is not ours

No file of Brawl's is published. Of Project+'s, the app has the code list built in (102 KB, `usb_gct_prefix.h`),
which a game on USB needs with the USB reader's codes added. The zips on the site are unpacked over Project+'s official Wii SD card,
and the one for less input lag alone has Project+'s `RSBE01.GCT` with our codes added. The app checks the files of Project+ it depends on
by hash (`RSBE01.GCT`, `gc.txt`, the loader and four menu files); costumes, music and stages may be anyone's.
The Wii Menu channel's certificates, ticket and headers are from the Open Shop Channel's forwarder (`wii/channel/base.bin`). Its
music is a track of Project+'s (`sound.bns`), in place of the sound of Brawl's own channel that Seimy's has.

## Tests

- `game-code/PPOnline/tests/test_*.py`: the port's own, against the PC client's sources and GekkoNet. Those that load
  a DLL run on Windows with `toolchains/`, those with g++ in Linux or WSL.
- `harness/tests/test_wii_online.py`: needs a Dolphin started with `PPR_PLAIN_WII=1` for the console's side: our own
  hooks into Brawl off, and page protection on (`HLE.cpp`, `MMU.cpp`, `Jit_LoadStore.cpp`). `PPHARNESS_WII_WAITING=1` plays a console
  without rollback, `PPHARNESS_WII_BURN_MS` a slower one, `PPHARNESS_WII_LINK=bad_wifi` over a bad connection (netsim).
- `python -m pytest tools/wii`: releases, the server's time, and the app's updates on a card in every state (g++, on Windows WSL's).
- `python tools/wii/lag_codes.py`: the codes in the app, the tool and the website are the same.

Dolphin's CPU and GPU aren't timed like a Wii's: how deep a rollback a console really affords, and the lag on a CRT, can
only be measured on one. The test bench above does that, except for the lag on the TV.
