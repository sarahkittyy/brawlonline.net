# Music tab: every stage's songs, their odds, and custom music

Status: design and mockups, 2026-12-22 (board card 2310). Nothing is built in the launcher. The files reach the game
through the SD card overlay of board card 2305 (branch `skins-client`, its `docs/design/skins-library.md`); this
design adds no second way.

Mockups and measurements are not in git:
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
- **Menus are lists too**: `Menu`, `Results` (with the victory themes), `Credits`, `Training_Room` (the waiting room).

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

Music is its own page in the sidebar, under Skins. It has three tabs: **Stages**, **Custom**, **Install**.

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
- **Custom** is the switch for all custom songs at once. **Reset to default** resets every stage, after a
  confirmation.
- The game picker chooses the build. Each build has its own changes; the custom songs are shared.
- The menu's list is a card after the stages.

### 2.2 One stage (`out/stage.png`)

The layouts with their own list are buttons on the picture; layouts that share a list are one button.

- **Each song** has play, its chance as a slider and a percentage, and an on/off switch.
- **The list is sorted by chance.** Dragging the slider moves the song when it is let go. Dragging the row does the same thing
  from the other side: a song dropped between two others gets a chance between theirs, and one dropped at the top gets
  more than the first. So the order always means something, although the game's own order doesn't.
- **Off** songs are below the line. Dragging a song there, or its switch, turns it off. The last song that is on can't
  be turned off.
- **Balance**: every song that is on gets the same chance.
- **Reset to default**: this list as the build ships it. Custom songs leave the list and stay in Custom.
- **Add**: pick from Custom, import a file, or take a song of another stage.
- A song's menu: One track, Replace, Reset, and for a custom song Edit and Remove. (One track in the menu is the
  two-click way to a single song.)

Every change is saved at once and can be undone. Changes play from the next game start, with the mark the Skins page
uses for that.

### 2.3 One track (`out/one.png`)

**One track** turns the switches into a single choice: click a song and only it plays. It is a mode, not an edit: the
chances are kept, and clicking One track again brings them back.

### 2.4 Replacing a song

Replace gives a song's place to another one: the custom song takes its chance, and the built-in title stays beside it, struck
through. Reset on the row undoes it.

- It applies to this list only (decision 1).
- The new entry has its own volume, no start delay, and its own file name. So P+'s `_b` version of the replaced song
  never plays over it. The custom song has a **Last stock** slot for a second file, written as its own `_b`.
- The built-in file is never overwritten.

### 2.5 Custom (`out/custom.png`, `out/song.png`)

Every custom song: play, waveform, author, length, size, the stages it is on, a switch (off everywhere, places
kept) and remove. Files can be dropped anywhere on the page.

A song's own page has its name (the game shows it as the match starts), the loop, the volume, the last-stock file and the
stages it plays on. Clicking stages is the fast way to put one song on many.

**Loop** plays the last seconds and then the start of the loop, so the seam can be heard.

### 2.6 Install (`out/install.png`)

GameBanana's Sound section for Brawl, which has 295 entries: 190 are music and 105 are voices and effects, left out by their
root category. All 190 have a preview MP3 in the listing (`_aPreviewMedia._aMetadata._sAudioUrl`), so a song can be
played before it is installed. Link takes a pasted link, as for skins. Archives are read by `ppo-mod-pack` (zip, rar,
7z); every BRSTM or audio file in one becomes a custom song. One entry is 364 MB, over the 256 MB archive limit.

### 2.7 Words

New, for review: **One track**, **Balance**, **Loop**, **Last stock**. The rest are the launcher's or the skins
branch's own (Stages, Custom, Install, Import file, Link, Search, Newest, Installed, Reset to default, Reset, Add,
Edit, Replace, Remove, Off, Name, Save, Music). Song names are data.

## 3. Importing music

Formats: MP3, WAV, OGG, FLAC, M4A and BRSTM. A BRSTM is checked and kept as it is, with its own loop.

**Conversion** (in Rust, in the launcher): decode, resample to 32 kHz, encode DSP-ADPCM, write the BRSTM. The stock
songs measured (51 of P+'s 304) are all DSP-ADPCM and looped, 50 at 32 kHz and 49 stereo.

- Prototype (`enc/brstm.rs`): a 3:06 stereo MP3 became a 6.8 MB BRSTM in 4.4 s, with 29.5 dB SNR against the
  decoded MP3. ffmpeg reads it back at the same length.
- P+ plays it. A `Menu.tlst` with a disc song and a card song at odds 0 and this file at 40, on a Dolphin with the
  netplay codes: the game drew this file and streamed it, and its sound output matches the song (correlation 1.0 over
  4 s). One run, in the menus; the jump back at the loop's end was not reached.
- `brawl_assets` has a DSP-ADPCM decoder already, for playing the card's and the disc's songs in the launcher. The
  encoder is new. Decoding needs a crate (symphonia covers these formats; its licence and size are to be checked when
  this is built).

**Size**: 2.2 MB a minute in stereo.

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
  last-stock file.
- `<userData>/music/<game>.json`: per list, only what the player changed: the odds by song, songs added and replaced, One
  track. A song's key is its disc id or its file name, not its 0xF0xx id, which is only its place in a list.

Only changes are kept, so a new P+ release brings its new songs, and Reset to default deletes the list's changes. A
changed song that a release no longer has is ignored.

**The default list** is the release's own. My Music may have changed `tracklist/` on the card, so the launcher copies
the folder when it downloads a card. For cards already here it takes `netplaylist/`, which My Music never writes; on
P+ 3.2.1 the two folders are identical. When they differ at the first opening, the difference is the player's My Music
odds, and it is shown as their changes.

**Writing a list** (at Play):

- Songs that are Off are left out, except in `Results`, `Credits` and `Training_Room`, whose songs the game or our
  plugin also asks for by id.
- Card songs are numbered again from the list's first id. Custom songs are `bo/<first 12 of the sha>`, a name no disc
  or card song has: the game takes a file of that name from the disc first when there is one.
- If custom songs are off, or a file is missing, and nothing on the list is left on, the default list is used.
- A list stays under 3,797 bytes, the longest a shipping build has (Cobalt's Pokémon Stadium 2, 65 songs). How much more memory is free
  after it is not known. REX has a list of 78 songs.

## 5. Getting it into the game

One layer for skins and music, card 2305's: an overlay that Dolphin puts over the card at boot, one per game's card,
with the card file itself unchanged. The game's own saves are put back on the card afterwards. The music part gives
it a list of files: the changed `.tlst` files (literal bytes, a few KB) and the custom songs (read from the library's
files as the game streams them, overlay version 2).

What music needs from that layer:

1. **Room.** The overlay places files in the card's free space, and the cards are nearly full:

   | Card | Free | Custom music it holds |
   | --- | --- | --- |
   | P+ 3.2.1 | 50 MB | 23 minutes |
   | Cobalt X 1.35.2 | 85 MB | 39 minutes |
   | REX 0.5 | 190 MB | 86 minutes |
   | Combo Mode | 243 MB | 110 minutes |
   | REX Raturdays | 7.8 MB | 3.5 minutes |
   | vBrawl | 8.4 MB | 4 minutes |

   Skins use the same room. About ten songs fill P+, so music needs the overlay to show the game a larger card than the file: a
   bigger FAT, with the rest of the card read from the file at a new offset. The game already runs from 8 GB cards
   (Cobalt, REX). This is not built or tested.
2. **My Music's writes.** The step that puts the game's saves back on the card must skip `sound/tracklist/`, or the
   launcher's lists end up on the player's card as if they were the release's.
3. **EmissaryRecomp.** It has no overlay yet; skins need it as well. Its card code (`sd_card.cpp`) already serves ranges of the card from files
   on the PC when it builds a card from a folder, so it needs to read the overlay file, not a new mechanism.

## 6. Which games

| Game | Odds, One track, Balance, Off | Custom songs | Last-stock song |
| --- | --- | --- | --- |
| Project+ | yes | yes | yes |
| Cobalt X | yes (same code as P+) | yes | yes |
| REX | yes | yes | yes |
| REX Raturdays | only 23 of the 234 lists its stages name exist | yes, and the launcher can write the missing lists | yes |
| Combo Mode | yes (91 lists, under `rsbe/`) | expected, not checked | not checked |
| Brawl Minus | yes (81 lists) | expected: a changed version of P+'s code | not checked |
| vBrawl | yes | not as added songs: its codes have My Music's part, not the part for files on the card. A custom song can only stand in for a disc song's file, on every stage that has it | no |
| Brawl from the disc, other mods | no lists | no | no |

The cards and code sources were read for this table. Only P+ was run. Both engines read the same files, so what works
in Dolphin works in EmissaryRecomp once it has the overlay.

Replays, spectating and video renders use the replay Dolphin's card and keep the stock music.

## 7. Order of work

1. **The lists**: the tracklist reader and writer, the stored changes, the stage pictures, the Stages tab with playback. No custom
   songs. It needs only a few KB of the overlay, so card 2305's layer is enough as it is. P+, Cobalt, REX, vBrawl.
2. **Custom songs**: import, conversion, the song's page, Replace. Needs the larger card (§5).
3. **Install** from GameBanana.
4. **EmissaryRecomp's overlay**, with skins.
5. Later: finding loops, victory themes by fighter, sharing a set of changes.

## 8. Decisions

1. **Replace**: on this stage only (recommended), or everywhere the song plays?
2. **One track and Balance**: the layout shown only (recommended: Melee Battlefield keeps its Melee songs), or all of the stage's layouts at
   once?
3. **The list sorted by chance**, so that dragging a song up makes it play more often. Is that the reordering wanted?
4. **The first release**: step 1 alone (odds for the songs already in the game), or only together with custom songs?
5. **The hidden-song bug** (§1.1): reproduce it and fix it in P+'s five lists for everyone, apart from this tab?
6. **The new words** in §2.7.
