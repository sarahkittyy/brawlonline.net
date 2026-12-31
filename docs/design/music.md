# Music tab: every stage's songs, their odds, and custom music

Status: built 2026-12-22, on the Skins page as its Music tab since 2026-12-23 (board card 2310). It plays in Dolphin and
in EmissaryRecomp. The files reach the game with the skins, in the same SD card overlay (`docs/design/skins-library.md`
§7.1); music adds no second way.

Code: `launcher/src-tauri/crates/music` (lists, songs, import, changes), `app/src/{music_tab,skin_cards,song_player}.rs`,
`crates/skins/src/{card_list,library_setup}.rs` (`PlayerFiles`: music on the card beside the skins) and `bring_in.rs` (the
page's one import), `launcher/src/renderer/pages/music`. Tests: the crates' own, `harness/tests/test_music.py`.

The first mockups and the measurements are not in git:
- `run/design/music/music.html` (`?v=stages|stage|one|custom|song|install`; `render.sh` writes `out/*.png`), with
  P+ 3.2.1's real stages, layouts, songs and stage select pictures (`data.py`) over a staging shot of the launcher.
- `run/scratch/c2310`: the cards' tracklists and their parser, the song measurements, the BRSTM converter prototype.

## 1. How the game's music works

**A stage has a list.** `pf/sound/tracklist/<name>.tlst` holds the songs of one stage. The game reads it as the stage
loads, to `0x8053F200`. P+ 3.2.1 has 153 lists with 610 different songs, and 307 of those songs are on more than one
list.

- **A layout can have its own list.** The L, R and Z versions of a stage are other stages to the game. Battlefield
  has four lists (Battlefield, Melee, Lunar, SSE). Luigi's Mansion's four layouts share one. On P+, 51 of 68 stage
  slots have more than one list. The stage's `.param` file names the list (string at +0x18).
- **Menus are lists too**: `Menu`, `Results` (with the victory themes), `Credits`.
- **The online waiting room** is the stage Training Room, which can also be picked for a match, so both read `Training_Room`.
  The plugin plays Brawl's own "Online Training Room" there, whatever that list has, until the player changes the
  waiting room's songs (§4.1).

**An entry** is 16 bytes: the song's id, a start delay in frames (0xFFFF: at GO), a volume (0-127), the odds (one
byte), the file name, the title, and the time left at which the last-stock song starts.

- An id below 0xF000 is one of Brawl's own songs, read from the disc. 0xF000 and up is a file on the card,
  `pf/sound/strm/<file name>.brstm`.
- The volume counts for the card's files only.

**The draw.** Brawl adds up the odds of the list, rolls a number below the sum, and walks the list until the number is
used up (`0x8007923C`). So a song's chance is its odds divided by the sum. Read from the code:

- Only the ratio counts: all songs at 40 is the same as all at 1. Stock P+ has 1,084 of 1,098 entries at 40, so
  nearly every stage is already even.
- Odds 0 never plays. One song with odds is always that song.
- If every song has 0, the game takes a Brawl song that may not be on the list. The launcher never writes that.
- The order of a list changes nothing.

**My Music**, the game's own switcher, is a menu with that list and a slider per song. It writes the odds byte back into the
same `.tlst`. It can't add, replace or name songs, works one list at a time, and needs the game running. P+ also
opens it with Y on the stage select, to pick the song of one match. The Music tab writes the same files, so it needs
nothing from My Music.

**The last-stock song.** On P+, when a song's file has a second one named `<song>_b.brstm`, the game switches to it on
the last stock of a 1v1 (or at the entry's time). The stock card has six such songs.

**Online.** Each player hears their own songs. That is proven: different songs and lists, no checksum mismatch
(docs/gameplay-rollback-status.md, Phase 20). Since bug #443 our plugin reads the player's own `tracklist/` online
too. Nothing about music is sent to anyone.

### 1.1 P+'s hidden songs broke the draw (fixed 2026-12-22 in the plugin)

Five P+ lists have a song with id 0xFE00, which P+ hides. Its odds were added to the sum, but the walk skips it. When
the roll landed in its share, the walk ran past the end of the list and took whatever was in memory there, and **the
match had no music**:

| List | Hidden song | Chance of a broken draw |
| --- | --- | --- |
| Skyworld | Koopa Road | 20.0% |
| Mario Circuit | Gangplank Galleon | 9.1% |
| Fountain of Dreams | Victory Road | 8.3% |
| P+ Stadium | Boss Battle (Brawl) | 7.7% |
| Smashville | King Dedede's Theme | 6.2% |

Reproduced in the game with a list of one normal song at odds 1 and a hidden one at 250: offline `PlayID[1] Index[215]`,
then `PlayID[0] Index[425]`, no song file opened, and silence for the whole match (100 ms RMS 0.7; music is over 300).
Online (Unranked) and EmissaryRecomp drew invalid songs too. Online the id was 7, one of the invalid first picks logged in Phase 12
(all on Smashville), which this explains.

The plugin now gives the songs the walk would skip odds 0 for the length of the draw (`hkPickBgm`, docs/game-code.md), so
the sum and the walk agree. The hidden songs stay hidden, as P+ means them to be. It asks the build's own check
(`0x8004F978`) and not the id: REX, Raturdays and Combo Mode's offline codeset leave P+'s check out, and their songs from
0xFE00 up do play (19 of the 23 in REX's menu list). Test: `harness/tests/test_hidden_songs.py`.

The other builds' stage lists have none. A list the launcher writes never has this: a hidden song is listed as Off, and
turning it on gives it a normal id.

## 2. The page

Music is a tab of the **Skins** page: Characters | Textures | Stages | Music. Inside it are four views: **Stages**,
**Songs**, **Playlists**, **Install**, with the page's own search and game picker (the game picked is the one Characters > Downloaded
and Textures have too).

The page's one **Import**, **Link** and drop take songs as well as skins and textures, and nobody is asked which it is:
a song file, a GameBanana sound, or an archive or folder that has songs and no skin. From the Music tab, songs come first
of what has both. A song brought in while a stage or a playlist is open goes there, else it opens in Songs.

One colour means "yours" everywhere: amber, with the person icon the Skins page uses. Built-in songs are the theme
colour.

### 2.1 Stages (`out/stages.png`)

A grid of every stage in the stage select's order, with the game's own pictures (`MenSelmapPrevbase`, 312x112, with
the L, R and Z layouts along the top; the launcher extracts only the small icons today).

- **The mix bar** under each name has one segment per song, as wide as its chance. An even stage, a favourite, a
  one-track stage and a stage with custom songs all look different at a glance.
- The numbers are the custom songs (amber) and all songs that can play.
- A stage with one track shows its title on the picture.
- **Hover** opens the card into its song list with chances and play buttons. **Click** opens the stage.
- **Search** finds stages and songs: a song's name leaves the stages that have it.
- The game picker chooses the build. Each build has its own changes; the custom songs are shared.
- The menu's list and the online waiting room's (bug report #1021) are cards after the stages.
- **Many stages at once**: each card has a checkbox (shown on hover), and the bar over the grid has **All**. With some
  ticked, the bar's **Add** puts a song on every layout of each, in one change, so one Undo takes it back.
  - While something is ticked, a click on a card ticks it instead of opening it, Shift+click ticks a range, and the X or Esc
    clears all. The ticks stay after a song is added.
  - **Playlists**, beside Add, has a tick for each playlist: on all of the ticked stages, or off them (§2.6).
  - All ticks what the search leaves, and what was ticked before stays: "mario", All, "zelda", All. It never ticks the
    menu's card or the waiting room's, which can be ticked by hand.

### 2.2 One stage (`out/stage.png`)

The layouts are buttons on the picture; layouts that share a list are one button. Each list is changed by itself.
**All** changes every layout of the stage together: One track, Balance, Add, Replace and Reset to default then work
on all of them, so one song for a whole stage is one choice. Its list has the songs of every layout.

- **Each song** has play, its chance as a slider and a percentage, and an on/off switch.
- **The list is sorted by chance.** Dragging the slider moves the song when it is let go. Dragging the row does the same thing
  from the other side: a song dropped between two others gets a chance between theirs, and one dropped at the top gets
  more than the first. So the order always means something, although the game's own order doesn't.
- **Off** songs are below the line. Dragging a song there, or its switch, turns it off. The last song that is on can't
  be turned off.
- **Balance**: every song that is on gets the same chance.
- **Reset to default**: this list as the build ships it. Custom songs leave the list and stay in Songs.
- **Add**: pick from Songs, import a file, or take a song of another stage.
- A song's menu: One track, Replace, Reset, and for a custom song Edit and Remove. (One track in the menu is the
  two-click way to a single song.)

Every change is saved at once. A line under the filters says that changes play from the next game start, and its
**Undo** takes back the last ones.

### 2.3 One track (`out/one.png`)

**One track** turns the switches into a single choice: click a song and only it plays. It is a mode, not an edit: the
chances are kept, and clicking One track again brings them back.

### 2.4 Replacing a song

Replace gives a song's place to another one: the custom song takes its chance, and the built-in title stays beside it,
struck through. Reset on the row undoes it.

- The dialog asks where: **Just here** (the layout shown, or all of them under All) or **Everywhere** (every list that
  has that song). Just here is chosen at first. Reset on one stage after Everywhere keeps the others.
- Replacing saves no room: the card's own songs stay on it (§5.2).
- The new entry has its own volume, no start delay, and its own file name. So P+'s `_b` version of the replaced song
  never plays over it. The custom song has a **Last stock** slot for a second file, written as its own `_b`.
- The built-in file is never overwritten.

### 2.5 Songs (`out/custom.png`, `out/song.png`)

Every custom song: play, waveform, author, length, size, the stages it is on, a switch (off everywhere, places
kept) and remove. **All**, over their switches, turns all of them off for the picked game. Files can be dropped anywhere
on the page.

A song's own page has its name (the game shows it as the match starts), the loop, the volume, the last-stock file and the
stages it plays on. Clicking stages puts the song on them, and **All** on every stage.

**Loop** plays the last seconds and then the start of the loop, so the seam can be heard.

The loop's markers are taken by their boxes; everywhere else a click on the song plays from there. Each change of the loop
writes the song's file again (about 2 s), so one is saved at a time and then only the newest, and the markers stay where
they were put meanwhile (bug reports #1088, #1090).

The song can be zoomed in on (bug report #1166), down to 1 s of it: with the two buttons, which keep the marker taken last in
its place, or with Ctrl and the wheel at the mouse (the wheel alone scrolls the page). It then scrolls sideways. The closer it
is, the finer an arrow key's step: 0.1 s, 0.01 s, 0.001 s. The loop's two times are text boxes, to the millisecond: Enter or
leaving one sets it ("1:02.5", "62.5"), Escape doesn't. The waveform is then drawn from `music_outline`, 200
parts a second, which is read when the song is first zoomed in on; the library keeps only 240 parts a song.

### 2.6 Playlists

A playlist is a list of songs, the player's own and built-in ones, for every game. A stage keeps the playlist, not a copy
of its songs: a song that joins or leaves it does so on every stage that has it.

- **Songs into playlists**: each song in Songs, and its own page, has a button with a tick for every playlist and **New
  playlist**. The menu stays open, for several. The button is amber when the song is in one.
- **A playlist's page**: its name, its songs, and the stages it is on, as on a song's page. **Add** lists the player's songs
  and, below a line, every song of the picked game, and stays open too.
- **Built-in songs** are kept by their key (§4), so a game that has no such song leaves it out, on its stages and on the
  playlist's page. They take no room on the card, and play on with the custom songs off.
- **On stages**: from the playlist's page, from the bar over the ticked stages, and with **Playlists** on a stage's page
  (for the layout shown, or all).
- **Copy to playlist**, in that menu on a stage's page, makes a playlist of the songs that are on for the layout shown (or
  all), with the stage's name ("Battlefield", "Battlefield (Melee)", "Battlefield 2" when there is one), and opens it. The
  stage itself stays as it is.
- **Its songs play instead of the stage's**: every other song there, the build's and the player's, moves to Off, and One
  track ends. One of those can be switched on beside the playlist, and Add puts one more beside it. Two playlists on a
  stage play together. Taken off, the list is as it was before it: the switches and added songs from then are kept
  (`beside` in the file has only what plays with the playlist, `muted` the playlist's songs that are off there). An
  empty playlist, or one whose songs are all off, leaves the stage's own songs playing.
- Each of its songs has its own chance and switch on each list, and the playlist's name beside it. To take one off a
  stage, turn it off there or take it out of the playlist.
- A song put on a stage by itself too stays there without the playlist. On a song's page, the stages that have it only for
  a playlist show the playlist icon instead of the tick.
- A song is refused when a stage that has the playlist would get too long a list (§4: some 120 songs) or the card has no
  room (§5.2), in any game.
- Undo is for what is on stages, not for the playlists themselves. Removing a playlist with songs asks first.

### 2.7 Install (`out/install.png`)

GameBanana's Sound section for Brawl, which has 295 entries: 190 are music and 105 are voices and effects, left out by their
root category. All 190 have a preview MP3 in the listing (`_aPreviewMedia._aMetadata._sAudioUrl`), so a song can be
played before it is installed. Archives are read by `ppo-mod-pack` (zip, rar,
7z); every BRSTM or audio file in one becomes a custom song. One entry is 364 MB, over the 256 MB archive limit.

### 2.8 Words

Approved: One track, Balance, Loop, Last stock. New since: Music, "Only you hear it.", Undo, Just here, Everywhere, "Changes play from
the next game start.", Playlists, New playlist, "Playlist 1", Copy to playlist, Waiting room, and the errors in `crates/music`. The rest are the launcher's own. Song
names are data.

## 3. Importing music

Formats: MP3, WAV, OGG, FLAC, M4A and BRSTM. A BRSTM is checked and kept as it is, with its own loop.

**Conversion** (`audio.rs`, `brstm.rs`): decode (symphonia), resample to 32 kHz, encode DSP-ADPCM, write the BRSTM. That
is the format of the game's own songs: of the 51 measured of P+'s 304, all are DSP-ADPCM and looped, 50 at 32 kHz and
49 stereo. So a converted song has the quality and the size of a stock one. The game plays no smaller format: DSP-ADPCM
is the only compressed one its streaming has, and a lower rate or mono would sound worse than the stock songs.

- Prototype: a 3:06 stereo MP3 became a 6.8 MB BRSTM with 29.5 dB SNR against the decoded MP3. ffmpeg reads it back at
  the same length.

**Time**: about half a second to a second for each minute of sound. An import converts up to four files at the same time
(one, of those over 24 MB), and each song is in the library, and on the page (`music_added`), as soon as it is done. The
library's lock is held only to save a song, so everything else in the tab is answered meanwhile (bug report #1003). A
damaged file is refused and doesn't stop those beside it.

**From another game** (`Music::take`, bug report #1032). The Add and Replace windows list the songs on the cards of the
player's other games too, each under its game, without those the game shown has itself (the same file name). Lists also
name songs whose file isn't on the card (195 of Cobalt's 1,314), which are left out (`CardMusic::songs_there`). Picking one
copies its BRSTM into the player's library as a song of theirs, with the volume its list gives it and its last-stock song,
so it plays in every game and stays when the other game is removed. A song that they have already isn't copied again.

**Size**: 2.2 MB a minute in stereo. P+'s 304 songs are 958 MB: half of them are under 2.9 MB (they loop early), the
largest is 9.6 MB. A song with a short loop can be cut to it; a whole 3-minute song is about 7 MB.

**Loop**. A BRSTM can only loop back to a multiple of 14,336 samples (0.45 s). The converter moves the loop start up to the next multiple and the end by
the same amount, copying the samples after the start: the loop's length and seam stay exact.

- Default for a new song: the whole song loops, with silence trimmed at both ends.
- `LOOPSTART`/`LOOPLENGTH` tags are used when a file has them.
- Finding a good loop by itself is a later step.

**Loudness**. P+ evens out its songs with the volume byte. The stock songs measured have a median of -11.2 LUFS with a
spread (standard deviation) of 2.4 dB; counted with their volume byte, about -16.1 LUFS with a spread of 1.7 dB. (This takes the byte as a
linear gain, which fits the numbers best.) So the launcher measures a new song and sets the byte that puts it at -16; a
song quieter than that is also raised in the conversion. The slider on the song's page changes it from there.

## 4. What is stored

- `<userData>/music/songs/<sha256>.brstm` and `library.json`: name, author, source, length, loop, volume, on/off, the
  last-stock file; and the playlists: name and songs.
- `<userData>/music/<game>.json`: per list, only what the player changed: the odds by song, songs added and replaced, the
  playlists on it, One track. A song's key is its disc id or its file name, not its 0xF0xx id, which is only its place in a list.

Only changes are kept, so a new P+ release brings its new songs, and Reset to default deletes the list's changes. A
changed song that a release no longer has is ignored.

**The default list** is the release's own. My Music may have changed `tracklist/` on the card, so the launcher copies
the folder when it downloads a card. For cards already here it takes `netplaylist/`, which My Music never writes; on
P+ 3.2.1 the two folders are identical. When they differ at the first opening, the difference is the player's My Music
odds, and it is shown as their changes.

**Writing a list** (at Play):

- Songs that are Off are left out, except in `Results` and `Credits`, whose songs the game also asks for by id.
- Card songs are numbered again from the list's first id. Custom songs are `bo/<first 6 of the sha>`
  (12 when two songs begin the same), a name no disc or card song has: the game takes a file of that name from the disc first when there is one.
- If custom songs are off, or a file is missing, and nothing on the list is left on, the default list is used.
- When a list is too long with its titles, the longest are cut until it fits: 70 songs keep some 20 characters each, 100 songs
  some 6 (bug #1037: a playlist of 70 songs was refused at some 60). The game shows a title as the match starts.
- A list has at most 3,328 bytes (some 120 songs), and 128 songs (`TLST_MAX` in the plugin), or as many bytes as the build itself
  gives it. The game reads it to `0x8053F200`,
  and P+ 3.2.1 (and Raturdays) keep the fighter commands of a landing at an edge at `0x8053FF00` (`Edge.asm`). The limit was
  3,797 until bug #1017: a longer list went over those commands, a wavedash at an edge froze the fighter, and online games
  desynced. The next thing there is Turbo mode's code at `0x80540098`, in REX and Cobalt too (Cobalt's own longest list, 3,797
  bytes, reaches into it).
- What an older launcher let grow longer is cut at Play: the last songs are left out, and the page shows them as off.

What each game plays belongs to a profile; songs and playlists are shared ([skin-profiles.md](skin-profiles.md)).

### 4.1 The waiting room

`Waiting_Room` is a list of the launcher's, not a file: its songs are Training Room's, with only "Online Training Room" on
(all of them in a build whose list lacks that song, as Cobalt's). When either list is changed, `Training_Room.tlst` gets the
songs of both. Those only the waiting room has are at odds 0, so no match draws them. After the names come the waiting room's
odds, one byte for each song, and `ROOM`. The file size in the header counts them, and the game reads nothing there.
`hkPickBgm` in the plugin draws by those odds while the room runs; without them it plays "Online Training Room".

The two share the file's room (some 120 songs), so either can be the one that is full. Test: `harness/tests/test_music.py`.

## 5. Getting it into the game

### 5.1 The overlay

One layer for skins and music: an overlay that Dolphin or EmissaryRecomp puts over the card at boot, one per build's card.
Music gives it the changed `.tlst` files (a few KB) and its songs, whose bytes are read from the library as the game
streams them. **The card's file is never written**, so its hash stays the same.

The other ways were compared:

| Way | Why not |
| --- | --- |
| The texture folders | They repaint a texture as the game draws it. Nothing in them is ever looked up for a sound. (They stay the way to add textures, `skins-library.md` §7.3.) |
| Riivolution-style disc patches | They cover the disc's files. The songs and lists of these builds are on the SD card. |
| Writing the songs on the card | The hash changes, so the player can't host a room of that game without everyone downloading the card; P+ has 50 MB free; a P+ update replaces the card and the songs with it. |

Who gets it:

| Start | Music |
| --- | --- |
| Play (Unranked, Ranked, Direct, P+ rooms, a game switched to in a search) | yes, on this player's machine only |
| A game by itself, Project+ too | yes |
| Rooms of Other Games | no: the whole machine is run on the host's card, so everybody needs the same bytes. The card is read as it is |
| Replays, video renders | yes: the song the game had, when this player's list has it (`replays.md` §6.4; bug report #1127), else one of the list's. Not an older Project+ release's replays |
| Spectating, a room's game watched from the room | yes: a song of the watcher's list, by its odds, as in a game of their own, whatever the players hear (bug report #1185) |

My Music's changes to a list the launcher has not changed are saved on the card and show in the tab. In a list the
launcher has changed, they last until the game is closed.

### 5.2 Room: a larger card for the game alone

The cards are nearly full: P+ has 47 MB free (20 minutes of music). The songs replaced can't make room either, because
the card's file is not written.

So the game sees a **card 2 GB larger than the file** (`skins-library.md` §7.1), with the skins and the music on it. It
costs no disk space beyond the songs.

- **Skins come first.** Songs can take what is free on the larger card less 256 MB. All the skins that can be on at once
  (64) take some 200 MB, so music never pushes one out. On P+ that leaves about 1,790 MB, or 13 hours of songs. (A card that
  can't be made that much larger takes less: vBrawl's 420 MB. It was 1 GB larger until bug report #1100, 800 MB of songs.)
- **Plugin updates** write the real card, whose free space is untouched. What the game saves goes back there too.
- A song past the limit is refused as it is put on a list: "There is no room for this song on the game's SD card."
- If the overlay can't be made with the music, the game starts with the skins alone, and the launcher logs why.

### 5.3 Someone who only replaces songs

A 3-minute song is about 7 MB, so some 270 full-length ones fit in one game. Before that nobody sees anything about room.
Those in Songs that are on no list take none.

### 5.4 EmissaryRecomp

It reads the same overlays from its own list of cards (`<list>.cards.txt`), and streams a song from the library's file as
Dolphin does. Nothing in it is there for music alone.

### 5.5 Playing songs in the page

On Windows the launcher's own process plays them (`song_player.rs`), as it does its notification sounds: a song the page
plays is WebView2's in the volume mixer, whose volume there is lost with each of its updates. On Linux it plays them too,
through PulseAudio's library (PipeWire's stand-in for it as well): the page would decode and play with the system's
GStreamer, which without gst-plugins-good reads no WAV and has no output, so nothing was heard (bug report #995). The
page plays them on macOS, on a Linux without libpulse-simple and with the AppImage's own WebKitGTK. All loop at the
sample, as the game does. A song nothing can play says "This song can't be played.", and main.log says why.

**The queue** (bug report #1015) is the page's (`player.ts`, `queue.ts`). A song in it plays to its loop's end, fades out for 4
seconds over the loop's start, and the next one plays. With nothing after it a song stays in its loop. A song
that can't be read is skipped. A whole song on its own page (its loop is being set) and an Install preview are not
followed by the queue. Leaving the Music tab or picking another game stops the song and empties the queue.

- **Play** on a stage's page: the songs that can play on the layout shown, the likeliest first. On a playlist's page: its songs.
- **Shuffle** over the stages: one song of each stage in any order, or of each ticked one, from one of its layouts and
  by the songs' chances, as a match there would have. No song comes twice. The player names the stage.
- **Add to queue** is in a song's menu on a stage, and a button in Songs and on a playlist's page.
- The player has Previous (the song again from 3 seconds on), Next, and the queue's list: a click plays a song and skips
  those before it; each can be taken out; Shuffle and Clear are for all of it.
- The next song has a timer of its own, not the fade's: the web view runs chained timers once a minute when its window
  is hidden for long.

## 6. Which games

| Game | Odds, One track, Balance, Off | Custom songs | Last-stock song |
| --- | --- | --- | --- |
| Project+ | yes | yes | yes |
| Cobalt X | yes (same code as P+) | yes | yes |
| REX | yes | yes | yes |
| REX Raturdays | only 23 of the 234 lists its stages name exist | yes | yes |
| Combo Mode | yes (91 lists, under `rsbe/`) | expected, not checked | not checked |
| Brawl Minus | yes (81 lists) | yes (heard in the menu and a match, and online by its owner alone) | not checked |
| vBrawl | yes | yes, through our plugin (below) | no |
| Brawl from the disc, other mods | no lists | no | no |

**vBrawl** has My Music's part of the codes, not the part for songs on the card. There the plugin plays them
(`own_songs.cpp`, `docs/game-code.md`; bug report #1032).

## 7. Later

1. Last-stock songs in vBrawl.
2. Finding loops, victory themes by fighter, sharing a set of changes.

## 8. Decided

1. **Replace** asks each time: Just here (first) or Everywhere.
2. **Layouts** have their own lists, with All for the whole stage at once.
3. **The list is sorted by chance**; moving a song changes its chance.
4. **Custom songs are in the first release.**
5. **The hidden-song bug** (§1.1) was fixed apart from this (card 2313).
