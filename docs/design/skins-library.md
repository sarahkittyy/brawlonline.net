# Skins library

The Skins tab: install a skin from a file, a link or a listing, keep it in a library, turn it on or
off, and play it in Project+ as an extra CSS slot, offline and online. The player sees their skins, and
so does a player who has the same one on (§8.1): every other machine shows a costume of its own. Each skin in the library has a
picture the game renders. Branch `skins-client` (card 2305), built on the preview
(docs/design/skins.md). Not on main and not released.

The first version is this client side alone. Skins that every player of a match sees (a catalog on
our server, curated by admins, with requests, downloads and the match's agreement on each port's
skin) were built too and are on branch `skins`, with their document `docs/design/skins-sync.md`. The
commit that made this branch client-side is one removal, so reverting it brings the catalog back.

## 1. Decisions

| Question | Decision |
| --- | --- |
| Where skins come from | A file the player picks (.zip, .rar, .7z, .pac, .pcs, Melee's .dat), a link, or the Install tab's list: GameBanana's key-less `apiv11`, SSBM Nucleus (Melee's skins, made into Project+ ones: melee-skins.md) and our own server (own-mods.md), each behind a trait (`listing.rs` `SkinListing`). |
| Who sees them | The player, on their own machine, and players who have the same skin on, from their own copy (§8.1). No file is uploaded or sent: a pick carries short ids of the skin. |
| What is stored | The costume file LZ77-packed (a plain ARC is packed like the game's own) and, when only float noise kept its skeleton off the stock one's, aligned with it (§10.3); named by the SHA-256 of what is stored, plus the CSS portrait, stock icon and battle portrait PNGs the pack had. |
| How the game gets them | An SD card overlay that Play's Dolphin or EmissaryRecomp reads the card through (§7.1). The player's card is never written. |
| Which slots | New slots appended after the card's own slots in Masquerade's list. Each one loads a file number the card does not use (§3). |
| When changes apply | The next time the game starts. The overlay is read at boot. |
| Pictures | Rendered by the game itself, keyed out, and cached as PNGs (§5). The live view stays as the detail view. |
| Builds | Project+ only for now. §7 covers BrawlEx and vBrawl. |

## 2. Store (`crates/skins/src/library.rs`)

- `<userData>/skins/library/<sha256>.pac` is the costume as imported. This can be LZ77 0x10 or
  0x11, or a plain ARC. An uncompressed ARC loads fine from the card; this was checked in game.
  The SHA is of these bytes, which are the bytes the game loads.
- Optional pictures: `<sha256>.csp.png`, `.stc.png` and `.bp.png`. When the player gave the skin another (§5.1),
  the mod's is kept beside it as `<sha256>.<kind>.mod.png`.
- The manifest is `<userData>/skins/library.json`: `{ "v": 1, "skins": [LibrarySkin…] }`. If the
  manifest is damaged, it is moved aside to `library.json.bad` and the library starts empty.
- `LibrarySkin` (camelCase) has these fields:
  - `sha256`, `size`, `build`
  - `fighter`: Masquerade's cosmetic id
  - `kind`: gmCharacterKind
  - `baseSlot`: the CSS slot of the build's own list that the skin stands for. It gives the team
    colour and is the fallback for anyone without the file.
  - `fallback`: the CSS slot the player chose for the others to see instead (§8.2); not set = `baseSlot`, or the
    costume the skin takes the place of
  - `slot` and `fileNo`: set only while the skin is enabled, and local to this machine
  - `enabled`, `name`, `source` (`file` or `gamebanana` with mod id, file id and page), `addedAt`
  - `checks` (§4), `hasCsp`, `hasStc`, `hasBp`
  - `madeBy`, `given`, `was`: of a skin made from a Melee costume, for making it again (melee-skins.md); what it was made
    from is beside it as `<sha256>.melee`
  - `origin`, `fileSha256`: the costume's path in what was imported, and the SHA-256 of its file there (§8.1)
  - `custom`: the kinds of picture the player gave it (`csp`, `stc`, `bp`); `picturesAt`: when one last changed
    (milliseconds), so the pictures file for matches (§8) is made again
- Importing (`import.rs`):
  - Reads zip archives (stored and deflated entries), checking each entry's CRC, and finds `Fit<Name>….pac`
    costumes.
  - Skips a fighter's other files: moveset, motions, effects, Kirby hats, alternate models
    (Spy, Dark, Fake), entry, result and Final Smash files.
  - When an archive has one version of a costume per build, it keeps the Project+ one. The folder
    and file words decide which is which, with vBrawl/Brawl versions last.
  - Matches pictures to costumes by name. When there is only one costume, the only picture of
    each kind goes with it.
  - Some packs count their pictures from 1 instead of using the costumes' numbers (costumes 00, 01, 03
    with pictures 1 to 3). Where there are as many as costumes, they go to the costumes in order.
  - Limits: 64 MB for a picked file or a download, 32 MB unpacked for one entry, 2048² for a
    picture.
  - .rar and .7z are read too (§10.2).

## 3. Slots and file numbers (`extra_slots.rs`)

Project+ has 44 Masquerade lists, `pf/info/costumeslots/<cosmetic:02>.masq`. Each is a series of
(team colour, file number) pairs ending at colour 0x0C, at most 50 slots. A slot loads
`pf/fighter/<folder>/Fit<Name><NN>.pac`.

- Each enabled skin of a fighter appends one pair in `addedAt` order. The pair's colour is the
  base slot's, so the slot is `card list length + index`. Mario on 3.2.1 has 18 slots, which
  leaves 32 free.
- **Knuckles has 25 slots, so 7 extra ones** (`costume_slots.rs max_slots`). His list is the last in the game's
  memory (`0x80547000` + 42 * 102), and data of Project+'s codes lies from its byte 52 on. Until 2026-12-29 an 8th
  skin's pair and the list's end were lost there: the character select went on past his skins into slots with no
  costume (bug report #1152).
- A game has at most 64 skins on (`library.rs MAX_SKINS_ON`), Project+ and the other builds each. The map of
  extra slots in the plugin and the core has 64 entries (§8), and an extra slot missing from it would go to the
  opponent as it is. `set_enabled` and `set_replace` refuse one more; `place` stops there too.
- The file number is one the card does not use for that fighter: no Fit file, not in its list,
  and not in its companions' lists. Numbers start at 50 and go up to 99, without 61 and 62: Project+ loads
  the hidden costumes AltR and AltZ by those (`AltCostume.asm`), so until 2026-12-23 a fighter's 12th and 13th
  skins showed as them. Two fighters are different:
  - **Wario**: 6..11 when the base is the classic suit, otherwise 48..99 without numbers where
    n % 16 == 15.
  - **Game & Watch**: one model per range of numbers, so a whole free range (30 or 40) is used,
    which allows at most two extra slots.
- **New skins are on.** What an install, a link or an import brings is turned on in Project+ at once, as many of
  its costumes as there is room for, in their order; the rest stay off (`Library::adding`). A skin that was in
  the library before stays as it was, and in the other builds, where it would replace a costume, a new one is off.
- **Room.** Each skin comes to the page with `room`, how many more like it fit (`Library::extra_room`): 32 to 35
  for most fighters on 3.2.1, 2 for Game & Watch, 0 for Wario in the classic suit, whose six numbers Project+ has
  taken. A skin that finds no room is turned off (`drop_unplaced`), so none is on that isn't in the game.
- Files that follow a costume's number are copied from the base slot under the new number: the
  partner's costume (Sheik for Zelda and back, Zero Suit Samus, Wario-Man, Giga Bowser). The game
  waits for good on a file it can't open.
  - **Kirby's hats** (`kirby_hats`). When Kirby is in a match the game loads a hat for each other fighter, and those
    of Donkey Kong, Falco, Mewtwo, Olimar, Jigglypuff and Snake go by Kirby's own costume (`FitKirbyDonkey<NN>.pac`);
    the other fighters have one for every costume. So a Kirby skin gets those six under its number, the base
    costume's: from the card, or from the disc, which has 00-05 of four of them (another costume's when the disc
    can't be read). Until 2026-12-26 they were copied for a skin of the fighter copied instead, which needs none, and
    a match with a Kirby skin and one of the six never finished loading (bug report #1077). A hat that comes with a
    skin is not used. Online the skin plays under the stock costume's number, so its hats are there.
  - **The model beside the body** (`Fit<Name>Etc<NN>.pac`: Peach's parasol and Toad, Link's hookshot; also
    Ganondorf, Pit, Dedede, R.O.B. and Knuckles) is asked for by the costume's number or by the first of its ten,
    so it is copied for both (`beside_body`). Until 2026-12-23 it was not, and a skin of these fighters never
    finished loading.
  - **The effects in it.** Sonic's, Knuckles' and R.O.B.'s `Etc` files also hold the fighter's effects, a set for
    each costume named after its number (`ef_sonicX05`), and Project+ looks the set up by the number of the costume
    being played (`EffectsEX.asm`). The copy's set gets the copy's number (`name_effects`). Until 2026-12-24 it kept
    the first one's, and offline a skin in a new slot had none of them: no trail or glow on Sonic's spin dash (bug
    report #1018). Online the skin plays under its base costume's number, so they showed.
  - Two fighters that carry each other's files never get the same number: a Samus skin's copy for Zero Suit Samus
    would otherwise overwrite a Zero Suit Samus skin (`place`, by folder).
- The overlay also carries:
  - the CSP brres with one texture per new slot
  - `InfFace<n>.brres` (battle portrait)
  - the stock icon in `StockFaceTex.brres`
  These are encoded C8 with an RGB5A3 palette. Direct RGB5A3 made a 9 KB InfFace, and the game
  froze while loading the match: its buffer holds about 3.5 KB per portrait. When a skin has no
  picture, the base slot's own picture is copied.
- Slots and numbers are recomputed from the manifest and the card each time the game starts.
  They are never sent anywhere (§8).

A real Wii's card has the same slots, written on it by Make SD card (docs/wii.md, "Skins in slots of their own").

The card itself is never written while the game runs. What the game saves on it is kept and put on
the card afterwards (§7.1).

## 4. Checks (`costume_check.rs`)

These run on import, against the stock costume of the base slot on the player's card.

- **Bones**: names, parents, and the bind pose's scale, rotation and translation are compared
  with the stock costume's. The result is `same`, `different` or `unknown` when there is no stock
  costume. A skin whose skeleton is different would animate as a bent mesh.
- **Size**: the costume, unpacked and with its model built, takes at most its fighter's limit,
  `skin_check::max_memory` (§11.1: what the fighter's resource heap leaves beside the fighter's
  own files, measured). The same limit holds online and offline. (`fits` says so of the file alone; the
  verdict of the whole.)
- A skin that fails either check stays in the library, marked as not usable, and can't be
  enabled. `set_enabled` refuses it, so the overlay only ever carries skins that passed.
- **Checked again** (`Library::recheck`): the checks keep the rules they were made under
  (`rules`, `CHECK_RULES`) and what the skeleton could be compared with (`basis`: nothing, the
  card, the card and the disc). Opening the library (the page's list) and Play check again the
  skins made under older rules and those that waited for a stock costume when the card or the disc
  is there now. A skin the stock skeleton now aligns is kept aligned (new sha256, its
  pictures moved along). A skin now refused is turned off. Each
  skin is checked once per rules and basis.

### 4.1 Looked at before installing (`looked.rs`)

Clicking a mod in the listing downloads it and puts it through everything an install does, into a small
library of its own: `<userData>/skins/looked/<source>-<mod>-<file>/`. The page then shows each costume
in it with the checks' verdict and its pictures, and installs all of them or the chosen ones from
there, with no second download. A mod's file never changes under its id, so it is looked at once per
machine, and its skins are checked again when the rules or the card change (§4). All of them together keep
to 128 MB; the ones opened longest ago go first.

The wait is GameBanana's: a file nobody fetched lately comes at 50-200 KB/s with up to 12 s before its first byte,
while the checks of a pack of 18 costumes take about a second. A download that sends nothing for 15 s is asked for
again from the byte it stopped at, four times in all (`sources.rs` `get_file`); until 2026-12-29 it was given up after
30 s, with an install of the same mod waiting behind it (bug report #1152).

A mod's page, installed or not, also asks GameBanana for what its author wrote and for the author's page
(`skins_aboutMod`), each time it opens. The description is HTML by a stranger: `description_blocks.ts` takes
only its text and lists out of it, so no picture, link or script of it reaches the page. It goes under the
pictures (in one column, under the costumes), where nothing moves when it arrives. Offline there is none.

### 4.2 Checked ahead (`checked.rs`)

The Install list says which mods work before one is opened: `crates/check_mods` puts every fighter skin on
GameBanana through the launcher's own checks, daily on the server, and writes what it found to
`/skins/checked.json` on the website (`website/skins/checked.json` is the copy in git). Only the results are kept: a download stays in memory, and what the check unpacks is
deleted before the next mod.

- **An entry** (one line a mod) has the file's number on GameBanana, its MD5 (the download must have it), the
  mod's date, and how many costumes are in it, play online and play offline only.
- **Standing**: verified (every costume plays online), partly (some do; the page has no mark for it, and
  opening the mod shows which), offline (what works plays offline only), unusable. A mod that isn't in
  the list has none.
- **An update isn't verified.** A mod whose date is the one in the entry is known. For any other date, the
  launcher asks GameBanana for the mod's files (once per mod and date), and the entry counts only when
  the file an install would take (`best_file`) has the same number and MD5. An edited description
  therefore keeps its mark, and a new upload loses it until the next run.
- The list carries `CHECK_RULES`. A launcher with other rules has no use for it, so a change of the rules
  needs a new run (it checks every mod again) and the new list published with that launcher.
- The launcher asks for the list at most once an hour and keeps the last one in
  `<userData>/skins/checked.json`. Without either it goes by the list it was built with (`BUILT_IN`), which is
  what staging has, where nothing serves the website.
- **Hidden mods.** The ids in `HIDDEN` (`check_mods/src/skins.rs`; for stages, `hidden` in `stages.rs`) are kept off the
  page: a push that adds one has the server publish its entry without a date or file, and the launcher leaves such a mod
  out of the list. A launcher from before 2026-12-30 only takes it for unverified: there it is gone while Verified
  is on, unless nothing a search finds is verified. A link to the mod opens it all the same.
- Opening and installing a mod runs the checks as before (§4.1): the list decides only what is shown.

**On the server** (`server/deploy/sarahvps2/pp-check-mods.service`, its timer, `pp-check-mods-publish`): about 09:20
UTC each day, and at once when a push brings another build of the checker (`.github/workflows/check-mods.yml`,
`pp-release check-mods`).

- A day's run looks at new and changed mods only. **A build with other checks looks at all of them again**: the
  state beside the list says what each mod was checked with, a hash of the checks' source (`build.rs`: the files listed
  there, without comments and tests) and the Project+ release. A change of what those files don't hold (which file of a mod is
  taken, how a verdict is counted) needs a new `CHECK_RULES`.
- With new `CHECK_RULES` it starts from the list in git, which came with them, instead of its own.
- Nothing piles up: a download stays in memory, what a check unpacks goes to a folder in memory that systemd deletes
  when the run ends, and on disk are the lists, their state, one Project+ card (2 GB, fetched from the release the
  launcher pins; the old one is deleted) and the disc's costume files (270 MB).
- The mods are strangers' files: it runs as a user of its own, without the game servers' files, the database or
  any address of the machine's networks. Each mod is checked in a process of its own with 4 minutes; one that crashes or hangs its check
  three days in a row is left alone, without an entry, until it changes. The list goes on the website through a step that checks its shape, and only
  when it has at least four fifths of the live one's mods.
- A website deploy leaves the published lists alone.

`journalctl -u pp-check-mods` has what it did. Another kind of mod is another `Kind` in `check_mods/src/main.rs`
(its listing, its check, its rules), with a list of its own: stage skins have one (`stages.md` §3.1).

**By hand**, for the list in git, which a launcher is built with and which new `CHECK_RULES` need (a stopped run goes on
where it was):

    cd launcher/src-tauri
    cargo run --release -p ppo-check-mods -- --lists ../../website/skins --card <P+ sd.raw> --disc <extracted disc>

(`--downloads 8 --checks 6` on a PC with cores to spare.) Numbers: §11.3.

### 4.3 Cards another tool changed (`stock.rs`, `card_costumes.rs`)

Players come from other skin tools. The P+ Modding Tool (github.com/LastZodiac/P-Modding-Tool) writes its
skins on the Project+ card itself, in the place of Project+'s costumes, and allows bones up to 0.01 off.
Such skins keep working beside ours: they stay in their slots, ours go after the list. But they are never
a stock costume to check against, or a skin aligned with one would play online with bones no other
player has.

- `stock_costumes.txt` has the sha256 (16 digits) of each of the release's 750 numbered costume files.
  `CardStock` compares the card's file with it before it is a base. It applies to a card that has
  `/Project+/NETPLAY.GCT`.
- A file where Project+ has none (Fox's first six): the disc's costume is the base, as on a clean card.
- A replaced file of Project+'s: the skin stands for another costume of the fighter that is still
  Project+'s, one of the same team colour first, that it is safe with (`pack::prepare_for_card`). Its own
  pictures, when the mod has none, are then that costume's too.
- None left: offline only (`noCard`), and checked again each time until one is back.

**Online** (`card_costumes.rs`, 2026-12-25). Until then nothing looked at such a costume itself, and it played online
with its own bones. Shown for one player's Mario: all 4 of their desyncs come back checksum for checksum when that
costume's bones are moved by 0.000001. 201 Project+ desyncs were played with the wrong player's costumes moved by 0.0001:
18 more go wrong on the recorded frame but with other values (likely the same, not shown), and 166 do not change.

- For Play, replays, videos and snapshots, every costume file on the Project+ card (numbered, `AltR`, `AltZ`) is
  compared by sha256 with the release's. One that isn't Project+'s gets exactly the bones of the costume it replaces
  (`align::fit`, §10.4) and goes in the overlay in the place of the card's: the player sees their skin as before.
- One that can't be fitted (another model's bones) is not shown online: a costume of Project+'s with the right bones is
  in its place, or none is left on the card and it plays as it is (the log says that it may desync).
- The card itself never changes; offline and in Training Mode the skins play as they are.
- `stock_skeletons.lzma` (140 KB, `tools/pplus_packs/stock_skeletons.py`) has the release's shas and the bones of each
  costume, so a card on which every costume was replaced can be put right too. A file where Project+ has none is
  compared with the disc's. Only on a card with the release's own `NETPLAY.GCT`.
- What was made is kept in `<userData>/skins/card-costumes/<card>/` and used until the card changes. Reading a card's
  854 costumes takes under a second; fitting one, a fraction of that.
- main.log has a line for each such costume (`skins/card-costumes`).
- Not covered: a tag's costume (`FitSheik$<tag>.pac`), which takes the place of whichever costume its player picks, so
  there is no one skeleton for it; costumes of the other builds; Knuckles', R.O.B.'s and Sonic's `Etc` files.

The tool's texture packs are folders of `Load/Textures/RSBE01`, which the Textures tab switches as one.
Packs put there while it is off join the others when it goes on again (`texture_packs.rs` `merge`).

### 4.4 One import (`bring_in.rs`)

A player has "a skin", and can't tell whether it is a costume file or a folder of textures (board card 2352). So
there is one import (a file, a folder or a link) in the page's head, the same on every tab, and it takes
whatever is in them (`skins_libraryImport`, `skins_importLink`):

- costume files (`.pac`, `.pcs`), in an archive or a folder, become skins with the pictures beside them;
- textures that repaint a costume of Project+ become skins (§7.4), any others a texture pack (skins.md §4.1) of the
  game picked on the tab, Project+ on Characters > Install;
- both at once: the costume files are the skins. Their textures become a pack, unless they repaint a costume of
  Project+: then they are the same skin once more, for Dolphin's texture folder, and are left out;
- loose texture files dropped together are one pack, named after their folder;
- stage files become stages of the player's (`stages.md`). On the Stages tab they are looked for first.

The page then opens where it went: Characters > Downloaded for a skin, Textures for a pack. An error or a refusal shows only
when nothing came of it. Downloaded then lists every fighter's skins, without a search, and scrolls to the first
that came (`reveal` in `skins_store.ts`); after an install from the list it does so when Downloaded is opened. An archive of more than 64 MB is read for its textures alone.

A file or folder that gives nothing for 20 s (a network drive that is gone, a cloud folder that stopped) is not
imported, and the page says so (bug report #1076: Import turned without an end). `main.log` names it, and also any
import that takes 20 s after its file was read.

## 5. Pictures (`thumbnails.rs`, `thumbnail_service.rs`)

The library shows each skin as the game draws it, using the same reasoning as the live preview
(skins.md §1). A model viewer outside the game gets props, special shaders and Game & Watch wrong.

How it works:
- The thumbnail Dolphin boots the preview replay with an overlay that holds:
  - the skins, placed as in §3
  - a blank Smashville: every MDL0's draw lists are set to RETURN in the clock variants
    `STGSMASHVILLE_0*`. The nested compressed ARC is packed again; unpacked (5.6 MB) it never
    finished loading.
- Two new Dolphin preview options:
  - `previewKey`: every EFB clear becomes magenta. Brawl clears again after its texture copies,
    so overriding only the XFB copy left the background black.
  - `previewStill`: P1 stays at home and taps right for three frames to face the camera.
- `previewView.quality` sets the JPEG quality. Above 90, the chroma is not subsampled.
- The service starts with a warm-up fighter, so that every shot is a swap. A first shot without a
  swap shows the P1 tag.
- For each skin, it swaps in the file number, waits 250 ms after the swap settles, then takes one
  frame from the MJPEG stream. That frame is keyed:
  - distance from magenta (clear at 60, solid at 140)
  - un-blended and despilled on edges
  - HUD rows ignored
  - specks dropped
  - cropped and fitted bottom-centred into 192×240
- Shots are taken in batches of 24, with the ones the page shows first at the front of the queue.
- Each picture goes to the page as soon as it is made, not with its batch.
- A skin's picture is made as soon as the skin is added, so it is usually there before the
  Downloaded view is opened.
- Rendering waits while the render queue (replay and clip videos) or the live preview is busy. One
  that starts in the middle of a batch takes the Dolphin over; the rest of the batch is made after it.

Measured with `harness/tests/test_skin_thumbs.py`, 1280×720 at IR 2:

| | |
| --- | --- |
| First picture after launch | 2.8 s |
| Each further skin, pick to frame | 0.59–0.67 s |
| Key + PNG encode | 8–12 ms |
| PNG at 192×240 | 45–48 KB |
| Dolphin working set | 710 MB (peak 716) |
| Blank-stage overlay, first build (release) | 0.3 s, then cached per card file |

As the launcher makes them (`--example thumb_times`, five Ness skins, nothing cached): the first
picture 4.9 s after it is asked for, then one every 0.7 s. So a library of 30 skins takes about
25 s, once.

The cache is `<userData>/skins/thumbs/<sha>.png`, limited to 32 MB, which is about 700 pictures.
The least recently used pictures go first, and a read refreshes a picture's time. Removing a skin
removes its picture.

The live view stays as the detail view. Clicking a picture starts it for that skin, and a close
button stops it, so the 700 MB Dolphin runs only while someone is looking.

### 5.1 A skin's own pictures: uploaded or made (`art.rs`, `art_service.rs`, `crates/costume_render`)

Many skins come without a CSS portrait, stock icon or battle portrait. The player can give a skin one of their own,
or have the launcher make it. Either is kept as the skin's picture (§2), so the game shows it from the next start,
and Reset to default brings back the mod's, or none.

- **Uploaded** (`skins_pictureSet`): a PNG or JPEG of up to 32 MB. One of the picture's shape fills it, an opaque one
  of another shape is cut to its middle, and one with see-through parts is kept whole, standing on the bottom.
- **Made** (`skins_picturesMake`, told by `skins_picturesMade`): `costume_render` draws all three from the costume
  file, with no Dolphin, no card and no disc.
  - It is a port to Rust of crephobia's costume-renderer (<https://github.com/crephobia/costume-renderer>, MIT), and
    draws what that does: the fighter in the pose of Project+'s own portraits, with their camera, lights, shadows and
    framing. The poses are text files made of CSProject 2.6's scenes (`poses/`, `CREDITS.md`).
  - A port, not the C program: the files are strangers' (every read is bounds-checked; models, textures and pictures
    have a largest size), the C builds with GCC and Clang only, and there is no second program to ship for each
    system.
  - The original reads 4,096 points of a primitive, and some skins have more (one head has 12,561, and came out as a
    cage). The port reads them all.
  - A bone's place is in the file twice, as a matrix and as its own numbers, and in some costumes they differ. The
    original goes by the matrix, the port by the numbers, as the game does: a Piglin's head was four units over its
    body, and four R.O.B.s of Project+'s had no wheels.
  - Snake's weapons, Sheik's needles and Doctor Mario's pill are left out: they are meshes of the game's, and the
    launcher ships none of its data (`launcher/NOTICE`).
  - `art_service.rs` draws two skins at a time in the order they were asked for, the player's before the Auto
    switch's.
  - About 0.2 s a skin on one core. Checked against the original on 538 costumes of Project+'s card and 42 skins:
    the same pictures but for the above. `--example render` draws a file's.
- Pictures are kept at twice the game's sizes: 256×320, 192×224 and 64×64.

Until 2026-12-25 the thumbnail Dolphin photographed each skin twice, its body and then its head: 7 s for the first
skin and 3 s for each after it, in the fighter's standing pose, seen from its side.

## 6. The page (`pages/skins/skins_page.tsx`)

Four tabs in one head (Characters, Textures, Stages, Music), with Import at its end (§4.4); files can also be dropped anywhere on the page.
`skins_store.ts` keeps what was showing (tab, view, fighter, search, source) while the launcher runs. The person icon
beside the tabs says "Only you and players with the same skin see it."

**Characters** has two views, picked first in the filters (`character_views.tsx`), as Stages and Music have theirs:
Downloaded, with how many skins there are, and Install.

- **Install** (the default view, `install_list.tsx`): cards with the mod's screenshots (they step on hover), its
  likes, an "Installed" note with the skin's switch once it is in the library, or the Install button.
  - While a mod installs, its button fills up and says how many percent are done, here and on the mod's own page:
    70 for the download, 30 for the costumes' checks (`skins_listingProgress`; `install_button.tsx`). An install
    pressed while the mod's page is still looking at it joins that download (`turn_of`). Pointed at, the button is
    Cancel (`skins_listingCancel`): the download stops, unless the mod's page is looking at it too. Checks under way
    run to their end, but nothing goes in the library; installed again, the mod is there already.
  - The fighter (`fighter.tsx`, a popover of the stock icons) is All at first, and an X on it goes back to All. GameBanana lists every fighter's
    from the parent category 10131, and entries of no fighter of Project+'s are left out.
  - Search: `_aFilters[Generic_Name]=contains,<word>`.
  - Why a mod can't be installed is one of the page's own sentences; the launcher's log has the details.
  - Sort (`listing_filters.tsx`): most downloaded (at first), most liked, most viewed, newest, recently updated or by
    name, each a sort of GameBanana's own. A card shows the number or date the list is sorted by. GameBanana's list
    no longer says how often a mod was downloaded, so those numbers come after it (`skins_listingDownloads`,
    `Mod/Multi`).
  - Filters, a popover whose button says how many are on:
    - Added: past month, 3 months or year. GameBanana has no such filter, so the launcher reads its newest pages
      until one is older and sorts them itself (`list_since`; a year is five pages).
    - Featured: `_aFilters[Generic_WasFeatured]`.
    - Hide installed. A mod installed from the list meanwhile stays in it, with its switch.
    - Hide mature: those GameBanana shows only behind a warning (`_sInitialVisibility`). On at first, on the Stages
      tab too. The button's number doesn't count it, and Clear leaves it as it is.

    GameBanana's tags are no filter: most mods have none (on 2026-12-23 about 1 in 10 said whether the model is
    custom).
  - Brawl Mart was a second source until 2026-12-23: most of its
    entries' links are years old and many are dead.
  - **Verified** (§4.2): mods checked ahead have a mark, and the filter for the verified ones is on at first.
    With it on, further pages load until there are enough to show. A fighter without any verified mod
    shows them all, with the filter greyed out. A mod that plays offline only says so in words on its picture.
- **Downloaded** (`downloaded.tsx`): the player's skins under their fighters' heads, as tiles or a list, with the
  same fighter popover (only fighters with skins) and search, but its own choice of both, and the game its switches are for when there are
  more. A pack's skin has the mod's name and its own under it. Remove shows on hover and focus. In the list, the
  marks, the costume's number and the switch are in the same columns in every row, whether a row has them or not.
  - The skins a fighter got from one download are one entry (`packs.ts`, `pack_item.tsx`): how many of them are on,
    and a switch for all. In another build than Project+ it turns on as many as the build has costumes left for, in
    one step (`skins_turn`): none takes another skin's place. It is on while no more of them fit, and then turns
    them off. The pack opens to list them after it, each with its own switch. A mod's skins go by its
    GameBanana id or link; those from files, by the mod's name in theirs ("Mod (Gold)", "Mod (Red)").
  - A skin that failed a check shows a blocked icon with a tooltip instead of the switch.
  - Until a picture is ready, a spinner shows. If none can be made, the skin's own portrait shows, or the
    fighter's icon.
  - Under the list, `skins_on.tsx` counts the skins that are on in the game against the 64 it can have. At 64 the
    switches that are off are disabled, on every tab, and say why in a tooltip. A mod's switch in Install turns on
    all of its skins, so it is disabled when they don't all fit, in the game or on their fighter (`builds.ts turnOn`).
    When some of a mod's or a pack's skins are on and the rest don't fit, its switch is on, and turns them off
    (`switchOf`; bug report #1012).
- **Textures** (`texture_packs.tsx`, skins.md §4): the HD textures and the player's own packs, each with a
  switch, its size and Remove.
- **A page of its own** (`detail_frame.tsx`) opens over the list, which keeps its place; the arrow, Escape or the mouse's back button (`use_back_closes.ts`) goes
  back. On the left are the pictures and the live preview (`viewer.tsx`, a Dolphin started by Preview only).
  - A mod's (`listing_details.tsx`, §4.1): Install works at once; each costume has its verdict, and can be
    previewed or installed alone.
  - The button beside the name of a mod from the list, here and on an installed skin's page, copies a link to share
    (`copy_link.tsx`): `https://brawlonline.net/?mod=<id>`. The website's home page hands it on as
    `brawlonline://mod?id=<id>` (`website/script.js`; without the launcher it is the download page), and the launcher
    opens that mod's page over Install (`use_open_mod.ts`), logged in or not. `skins_listingItem` asks GameBanana for
    the one mod, and refuses one that isn't Brawl's or is taken down.
  - A skin's (`skin_details.tsx`): its pictures in the game, and a switch for each of the player's Brawl builds.
- A usable skin that isn't safe online has a no-Wi-Fi icon ("Offline play only."). In Downloaded that is so for the
  game picked there: in another build than Project+ it is up to the costume the skin replaces, or would if it were
  turned on (`build_online.rs`).
- **A skin's pictures** (`skin_pictures.tsx`): its CSS portrait, stock icon and battle portrait. A picture the mod
  has shows as it is. For one it lacks, the costume's own picture shows dimmed: it is what the game shows
  (`stock_pictures.rs` reads it from the card).
  - In the library each has a gear on hover or focus (`picture_menu.tsx`): Upload your own, Auto generate, and Reset
    to default once it is the player's (§5.1), which shows at once (the page has the picture under it, `before`). While one is made it has a spinner (`use_picture_art.ts`)
    with an X in it that cancels it.
  - Generate missing art, on a skin's page and in Downloaded's toolbar (for the skins listed), makes the ones they
    came without. While they are made the button is Cancel (`skins_picturesCancel`): the skins not begun yet are left
    out.
  - The toolbar's button (`generate_art.tsx`) can always be clicked: with no art missing it shows a tick.
  - The Auto switch beside that button (`use_auto_art.ts`; on at first) makes missing art by itself: the whole
    library's, then that of each skin that comes. It does so once for a skin: one whose art was
    cancelled, reset, or could not be made is left to the button, until the switch is turned off and on. What it asks
    for waits while a game is open (`auto` of `skins_picturesMake`).
- **Making room** (`clear_menu.tsx`): the library's size, and removing the skins that are off, all
  skins, or the cache (pictures and looked-at mods, both made again when needed).
- **Widths**: the page is a container and its queries are in `skins_page.module.css`. The grids add columns
  as it widens. Under 680 px the filters take two rows and a skin's own
  page one column.
- The lists use `VirtualGrid`, so only the rows in view are in the DOM. Pictures are requested for
  those rows only, and the listing loads more pages on scroll. The listing's images only come from
  `images.gamebanana.com`.
- **Apply on next start**: changing a switch shows a restart icon. Its tooltip is the existing
  add-ons string for a change that applies at the next start. Nothing restarts a running game.

What is on belongs to a profile, picked beside the title ([skin-profiles.md](skin-profiles.md)).

## 7. Cards, other builds and textures

### 7.1 The card list (`card_list.rs`, `card_writes.rs`)

An overlay belongs to a card, not to a Dolphin: a search of several games switches the build in the
same Dolphin (`docs/design/game-switch.md`), and Other Games starts any of them. So Dolphin is
started with a list, `[Core] WiiSDCardList`:

`{"version": 1, "cards": [{card, size, time, timeMs, overlay, writes, textures}]}`

- Dolphin looks up each card it opens (`OpenListedSDCard`). A card not in the list, or whose size or
  time is not the listed one, is read as it is.
- The files are in `<userData>/skins/cards/`: `play.json` (a game's start, Training Mode's too), `replays.json`
  (replays and watched games) and `renders.json` (their videos) with `<build>.replays.overlay` and
  `<build>.renders.overlay`, as Play may write its own meanwhile, `snapshot.json` (the snapshot makers),
  `textures.json` (skin previews, an older release's replays and room games: textures only), `<build>.overlay`,
  `<build>.writes`.
- An overlay has no dates of its own (`MADE`), so the same skins on the same card make the same
  bytes. A game-switch snapshot's fingerprint has the overlay's hash: a snapshot made with other
  skins is not used.
- **A larger card.** Cards are nearly full: the launcher's own downloads on 2026-12-23 had this much free, and a
  Project+ skin takes 0.5 to 1.2 MB, twice when it is safe online (§8).

  | Card | Size | Free |
  | --- | --- | --- |
  | Project+ 3.2.1 | 2,000 MB | 47 MB |
  | Cobalt | 8,192 MB | 78 MB |
  | Combo Mode | 3,800 MB | 231 MB |
  | REX | 8,192 MB | 181 MB |
  | Raturdays | 5,376 MB | 7 MB |
  | vBrawl | 670 MB | 7 MB |
  | Brawl Minus | 2,048 MB | 774 MB |
  | P+TMM training pack | 2,000 MB | 46 MB |

  So Play's overlays show the game a card up to 2 GB larger (`card_overlay.rs GROW_BYTES`, `write_play_overlay`;
  overlay version 3, skins.md §3.3). The image keeps its size. A FAT32 card has two equal file tables, one after
  the other: they become one table of twice the size, so the data starts where it did and no file moves. A card
  whose table has entries to spare (Raturdays) keeps both. vBrawl's grows by about 670 MB, all its table has
  room for. Previews and thumbnails keep the card's own size.
- **What the game saves.** Dolphin appends every write of the game to the build's `.writes` file
  (`BOSDWRT1`, then offset, length and bytes of each). When that Dolphin is gone, or before the next
  start, the launcher puts the files that changed on the card (`put_on_card`): replays, photos,
  stage builder stages, never a file of the overlay. If the card itself changed meanwhile, the
  writes are kept aside as `<build>-<time>.writes.kept` and the card is left alone.
- The previews and the thumbnail maker (skins.md §1, §5) keep the older `[Core] WiiSDCardOverlay`.
- **EmissaryRecomp** reads the same overlays (recomp `src/hle/storage/sd_overlay.cpp`), in Play, in the
  mods and in its snapshot makers. It has no JSON reader, so `<list>.cards.txt` is written beside each
  list, a line `<card>\t<size>\t<time>\t<overlay>\t<writes>` per card with an overlay
  (`recomp_list`). It gets `BRAWL_SD_CARD_LIST` (that file) and `BRAWL_SD_CARD` (the card it starts
  on, which it opens as `UserData/sd.raw`). What the game writes on a card is dropped when it closes,
  as it was without skins, so its `.writes` file stays empty: it only tells the launcher that the
  card's overlay is in use. Not in Training Mode: with `BRAWL_SD_KEEP_WRITES=1` the recomp fills the
  `.writes` file as Dolphin does. A release without it plays Training Mode without skins (its writes go
  on the card itself, which has the card's own file tables; the feature `keepsCardWrites`).

- **Training Mode** (`ListUse::Training`, bug report #1019; none until 2026-12-24) has the skins, stages and music of
  Play in Project+ on its own card. Its settings go through `.writes`, so the launcher puts them on the card when it
  closes, and before it changes the card itself (an update, the replays it copies there).

### 7.2 Skins in other builds (`replace.rs`)

Adding costumes to another build needs that build's own costume lists (BrawlEx's `CSSSlotConfig` and
`CosmeticConfig`, nothing at all in vBrawl), so there a skin **takes the place of a costume**: the
player picks the game and the costume, and the overlay has the skin under that costume's
file name (`pf/fighter/<folder>/Fit<Name><NN>.pac`). Nothing else changes.

- **The menu of costumes** has them as the character select does: in its order, by portrait, numbered by their place
  there from 00 (`build_pictures.rs costumes_shown`, bug report #1143; until 2026-12-29 it showed the files' numbers).
  A file's number is seldom its place: Ganondorf's files go 00, 04, 03, 02, 01, 05, so the red costume, fifth, is
  `FitGanon01.pac`. `skins.json` keeps the file's number (`replaces`). A file no place loads is last, as `45.pac`.

- The file is written in the form that build's own file has (packed or plain ARC).
- A skin may be as large as that fighter's largest costume in that build.
- **Online**, only with the skeleton of exactly the costume it replaces (fitted as in §10.3; a model only this build's
  costume has, as Mario's water pump in vBrawl, is added), and when it takes no more memory (§11.1) than the largest of
  the build's own costumes of the fighter.
  A skin in another costume's place is on this machine alone: the others see the build's own.
- **A game started alone** (Other Games) takes any usable skin.
- **Rooms** run the whole machine on the host's card, so no skins there.
- The number offered first is the one in the mod's own file name, else the first that can go online.
- A costume another skin replaces in that game is shown with that skin's name and can't be picked.
- A game without the fighter has no switch for the skin (`fighters.rs missing_from`): Brawl, whose three Pokémon are
  the Pokémon Trainer's and which has no Roy, Mewtwo or Knuckles, Combo Mode, which has no Roy, and
  Brawl Minus, whose Roy and Mewtwo are fighters of its own.
- Only the 42 fighters of Project+ are known (not the newcomers of Cobalt and REX), and only the games
  the launcher downloaded (`<netplay>/games/<id>/sd.raw`), not a card the player added.
- **Pictures** (`build_pictures.rs`, bug report #1069; until 2026-12-26 they stayed the replaced costume's): the skin's
  portrait, battle portrait and stock icon show in every CSS slot that loads the costume's file, for the skin's player
  alone. One the skin lacks, or that can't be painted, stays the costume's.
  - Which slots: `BrawlEx/CSSSlotConfig` (kind at 0x10, colour and file pairs from 0x20; from slot 0x3F on they are the
    mod's own fighters), else Brawl's list in `main.dol` (table at `0x80455458`), copied into `BRAWL`.
  - The pictures are painted into the build's own files in the format and size they have, so no file the game reads
    into memory grows. Only where textures share their pixels is one added beside them, as for the extra slots.
  - Vanilla numbers them CharNo * 10 (`InfFace211`, `InfStc.211`), BrawlEx builds CharNo * 50 with four digits.
  - Vanilla's character select shows the portraits in `menu2/sc_selcharacter.pac` (each packed by itself in its entry
    20), not `char_bust_tex/`, which the plugin's cards on the stage select read. The players' icons on the stage select
    are in `menu2/sc_selmap.pac`, the match's portrait is `info/portrite/InfFace<n>.brres` from the disc.

### 7.2.1 In the place of a Project+ costume

By choice, or when there is no room for an extra costume (§3), a skin takes the place of one of Project+'s own the
same way (`replaces["pplus"]`, the number in the costume file's name; `library_setup.rs replace_costumes`).

- Everyone who plays that costume has the skin on this machine, online too, so only a costume of exactly the skin's
  skeleton can be replaced, and only while the card has Project+'s own file there (`stock.rs`). A skin for offline
  play only can therefore be an extra costume but never take a place.
- The costume's file number stays what it is on every machine; the lock-in carries the costume itself. The skin
  is in `skins.json`'s `replaced`, not in `own` (§8.1).
- The skin's portrait, stock icon and battle portrait take the costume's place too (`replace_pictures`); one it
  lacks stays the costume's.
- Game & Watch's costumes 0-15 share one file and 20-23 another, so replacing one replaces its whole group.
- `costume_picker.tsx`: the first tile is the extra costume with how many of the fighter's are used, the others are
  the fighter's costumes. The arrows beside a skin's switch open it, and so does the switch of a skin without room.
  On the skin's own page the two faces under "You see" and "Others see" open it, each on its side (`place_faces.tsx`, §8.2).
- Tested in a Direct game where both players pick the replaced costume (`test_skin_online.py`): the one machine
  shows the skin on both, the other the stock costume, 3,169 checksums compared and none different.

### 7.3 Textures per build

Dolphin's texture folder repaints textures a game already has. It can't add a costume or change a
model, so it can't replace the overlay. Every Brawl build has the game ID RSBE01, so all of them share
`Load/Textures/RSBE01`. A build now has its own folder beside it, `Load/Textures/RSBE01-<id>`
(`RSBE01-pplus`, `RSBE01-cobalt-x`, ...; the list's `textures`), whose textures are found first. The
shared folder still applies to every build, so nothing a player has there is lost. The Project+ HD
pack installs into `RSBE01-pplus`. The player's own packs and EmissaryRecomp: skins.md §4.1 and §4.2.

### 7.4 Texture packs that are costumes (`texture_skins.rs`, `texture_encode.rs`)

Many "skins" are given out as a loose folder of textures (board card 2352: an Ivysaur, 16 PNGs). As a
texture pack it repaints the stock costume it was drawn for, in every match. Imported (§4.4)
for Project+, the costumes such a pack repaints become skins of their own instead.

**What a pack is for.** Dolphin names a texture `tex1_<w>x<h>[_m]_<hash>[_<palette hash>]_<GX format>`, the
hashes (XXH64) being of the game's own bytes. Every costume's textures on the card are hashed the same way,
so the names alone say which costumes a pack repaints, and what in it is something else. A palette's hash
tells apart costumes that share a picture and differ in colours. Textures that several costumes have go to
the one the rest of the pack is for.

**The skin** is the stock `.pac` with the pictures painted into its textures, each scaled to the size and
encoded in the format it has there (`.dds` is read too: BC1, BC2, BC3, BC7 and 32-bit). Nothing else in the
file changes, so the skeleton is the stock one's and the skin may show online (§8). The portrait and the
stock icon come from the pack when it has them.

**The sharp pictures** are kept as custom textures under the names of the skin's own new textures, in
`Load/Textures/RSBE01-pplus/.skins/<sha256>/`, so they show on that skin alone and the stock costume stays as
it is. The Textures tab doesn't list the folder; removing the skin removes its pictures.

**What stays a texture pack**, as before (the log says why):

- textures of anything but costumes; in a mixed pack the costumes become skins and the rest stays a pack;
- sharper copies of the game's own textures: compared at 8x8, less than 4% apart (an HD pack is no new costume);
- textures several costumes have when nothing in the pack says which is meant;
- packs of more than 20 costumes or 1500 textures, and a costume whose skin can't be turned on;
- every other build's packs: a skin there replaces a costume (§7.2), it has no extra slots;
- packs imported before this, and packs whose hashes are of another version's costumes.

## 8. Online

A skin's file never leaves its player's machine. The match is the same on every machine: the lock-in has a
costume every machine has, and a skin shown online has the stock skeleton (§10.3).

- **Lock-in.** An extra slot is this machine's alone, so the lock-in carries the stock slot it stands
  for (`baseSlot`), never the slot or its file number. Every other machine, replays and spectators
  show that costume, unless they have the same skin on (§8.1).
- **`Online/skins.json`** (launcher -> game, written at Play): `{"version": 1, "own": [{kind, slot,
  baseSlot, online, ids, pictures}], "replaced": [{kind, slot, costumes, baseSlot?, ids, pictures}]}`, every extra slot of
  this start and every skin in a costume's place. The core reads it again when it
  changes (`Online/Skins`), and GameBridge writes it into the plugin's SKINS section (`ppom.h`) as
  the map the plugin looks the picked slot up in. SKINS keeps the words the catalog's version uses
  as reserved, so that version needs no other layout.
- **The skin's file.** P+'s Tag Based Costumes load `pf/fighter/<folder>/Fit<Name>$<name in hex>.pac`
  for a port whose tag record has that name, and the plain costume when there is no such file. For
  the match the plugin lends the player's own port a record named with a reserved marker: `U+E001,
  U+E000|S` for CSS slot S (`FitFox$E001E014.pac`). The launcher puts that file on Play's card
  (`online/play_files.rs`), within the free space of the card as made larger (§7.1) less 8 MB.
- **In the teams' costumes** (a room's TEAMS, P+'s plain team battle) P+'s Tag Based Costumes do nothing while their
  Code Menu line is at its default, as it is online, so until 2026-12-26 a skin there had its pictures and the stock
  costume (bug report #1081). The line can't be set, as Dolphin compares it between the machines. In a match with a skin
  the plugin gives `gmSelCharData+0x33` (the team battle kind the loader looks at) the value 0 while the game asks for a
  fighter's files (`online_match.cpp hkFighterFiles`), and lends no tag records but the skins'. A skin whose stock slot
  the team colour replaces with another costume shows neither its pictures nor itself, the player's own too.
- **The waiting room** is this machine's alone, so its fighter keeps the extra slot itself (`training_room.cpp
  fillPlayer`), not the lock-in's stock one.
- **From game 2 on** the game loads the last match's P2 into slot 1 as the CSS is left, in the stock costume. The match
  setup asks the slots what they hold (`TrainingRoom::slotHolds`) and has a kept one load again when its tag changed.
  Until 2026-12-23 it took slot 0 for the only loaded one, and a P2's skin was gone after game 1.
- **Overlay v2** (Dolphin's `SDCardStorage`): those files' bytes come from the library's files, read
  when the game reads them, so the overlay does not hold them a second time.
- **Not safe online** (`checks.verdict` other than `safe`, or no room on the card): `online` is false
  and the port shows the stock slot online, on the player's own machine too.
- **Pictures.** The player's port shows the skin's battle portrait and stock icons in the match.
  - One small BRRES per skin (`online/pictures.rs`): textures `bp` 96x112, `stc` 32x32, `csp`
    128x160, each 8-bit indexed with an RGB5A3 palette as P+'s own are, at most 64 KB. Made from the
    library's pictures at Play into `<userData>/skins/pictures/<costume sha256>.brres`, and named in
    `skins.json`. Not on the card.
  - At the match's setup the plugin writes the port's skin into SKINS `picsWant`. Dolphin
    (`GameBridge SyncSkinPictures`) copies the file into the port's 64 KB buffer at `0x937C0000 +
    port * 64 KB` and sets `picsHave`. The buffers are in the MEM2 past the plugin's pool that IOS
    keeps for itself on a Wii and Dolphin's never uses: no heap of the game's is touched and nothing
    of it is in a match's saved state. `picsBase` is 0 when that memory is not free.
  - Brawl's HUD sets both pictures through MuObject `0x800B7224(obj, material, name, ResFile*)`: the
    portrait `InfFace.<n>`, P+'s stock icons (`0x80570D38`) `InfStc.<n>`. The plugin hooks it. The
    portrait's ResFile is part of the port's IfPlayer (`+0x294`; the five stock icon objects at
    `+0x8C..+0x9C`, the portrait's at `+0xB8`), and that IfPlayer's place in `g_IfMngr`'s list (`+0x4C`)
    gives the port. Stock pictures for a role the file lacks. Until 2026-12-26 the port was read at the
    IfPlayer's `+0x24`, which is the team in a team battle: a red player's skin had its pictures on
    every red player (bug report #1081).
  - The portrait is known by that ResFile and object, not by the name: the name is the one in the file, and
    Project+ 3.2.1's files have others than `InfFace.<n>` for costumes of 20 fighters (Roy's `Roy_Standard_1_BP`, all of
    Pikachu's). Until 2026-12-24 the plugin went by the name, so a skin that stands for one of those costumes had the stock
    portrait and icons online (bug report #1034).
- **Another game.** The extra slots are Project+'s. In a game switched to in place
  (`docs/design/game-switch.md`) the map is empty; that game's own skins are in its card's overlay
  (§7.2).
- **In the logs** (for bug reports). The launcher's main.log has the skins of each game start when they changed
  (`skins_text`): fighter, slot, name, GameBanana mod and file, and whether it shows online or why not. The game's log
  has each slot at its start, the skin of each lock-in (`Skins: locked in 0x16 slot 18 (159923262718)`) and of each
  port that plays one, with whether its pictures came. The digits in brackets are the same in both logs. A skin that
  plays offline only says so: the plugin leaves its slot in SKINS `offlineSlot` (+0x14, reserved before), which
  nothing else reads.
- `PPO_SKINS_IN_GAME=0` turns the whole Play overlay off.

Not built: the stage select's cards, the results screen's and the pause's pictures of a skinned port;
companions (Kirby's hats, Sheik with Zelda, Nana) stay stock online.

### 8.1 Players with the same skin

Two players who both have a skin on see it on each other, in every kind of match. Each machine shows its own copy,
in whichever slot it has it there. A player without it sees the stock costume, as before.

- **What a skin is known by** (`LibrarySkin::ids`): up to four parts of 12 hex digits (the start of a SHA-256), one
  after the other: the stored file the game loads; the file as it was in the download (`file_sha256`, skins added
  since 2026-12-23); the GameBanana file and the costume's path in it. Two skins are the same when they share a part,
  so the same mod is found when two launcher versions pack or fit it differently.
- **Which one a machine shows** (`Online/Skins` `Find`). The same stored file counts whichever costume it stands for.
  When only another part matches, the skin must stand for the same stock costume here, as the skeletons are only known to be
  the same then. Only a skin that may show online is told of or shown.
- **How it is told.** The lock-in between the games has `sk`, the ids; the match's setup has `sk` by port, which is also
  in the replay. In a room or a 2v2 party `room-ready` and the room's state carry `skin` (docs/rooms-protocol.md), for the
  coin too, before anyone readies. mm only passes it on, and leaves it out where the pick is hidden (a set's blind game
  1). Older games and servers ignore these keys and show the stock costume.
- **In the game.** GameBridge writes these bytes for each port into SKINS: `panels`, 1 + this machine's CSS slot with the skin's
  portrait (the room's and 2v2's panels, the stage select's cards), and `ports`, the slot of its marker file for the
  match. The plugin lends that port the marker's tag record, as it does the player's own, and asks for the skin's
  battle portrait and stock icons.
- **Both can pick it.** Brawl's X / Y step over a costume another panel shows. The plugin lets them stop on a skin's
  slot (`cssNextCostumeTaken`), or a player whose friend has the skin on could not. In the match the later port gets
  the shade of two players in one costume.
- **Two players who look the same.** One skin can be on two different costumes: an extra costume for the one, in the
  place of a costume for the other, or in the place of two costumes here. GameBridge writes which skin each port shows
  on this machine (SKINS `looks`, this player's port too), and `online_match.cpp` shades the later port when two have
  the same one, as for one costume. This shade is the machine's own: where the two players are in different
  costumes, neither is shaded. It is for drawing alone, and the match setup the machines compare leaves it out.
- **A skin in the place of a costume** has its file on the card under a marker too, with a slot number from 0x80 that no CSS slot
  has, for a player who has the skin as an extra costume.
- **Not shown:** on RANDOM, with P+'s alt costumes, and in team colours that give the player another costume.
- **Replays and watched games** show the skins that the watching machine has on (`ListUse::Replays`, `Renders`; until
  2026-12-24 the launcher gave them no skins, bug report #1019). Nothing is picked there, so their overlay has no extra
  slots: only the marker files, the skins in a costume's place and the stages that are safe online, with a `skins.json` in
  the playback (or render) Dolphin's own `Online` folder. Music stays Project+'s. A replay from before the ids (2026-12-23)
  doesn't say who played in which skin, so there only the ones in a costume's place show. While a
  playback Dolphin has the card open, a second one (Multiview) gets the same overlay. An older Project+ release's replay
  plays on that release's card, whose costumes the skins were not checked against: textures only.

### 8.2 The costume the others see

The player can choose which of Project+'s costumes the others see for a skin (`LibrarySkin::fallback`), whether the
skin is an extra costume or takes the place of one. So two skins that stand for one costume, or that replace two
costumes, can each look different to everyone else.

- **Which costumes.** The ones whose place the skin may take online (§7.2.1): the others' machines play the match with
  that costume's skeleton, so the skin must have it or be fitted to it (§10.4; `others` in `skins_replace_slots`, the rest
  are greyed out). Until 2026-12-27 only the ones with the very skeleton of the library's file, so a Ganondorf skin could
  replace his costumes in Melee's clothes and not be seen as them. A skin that plays offline only may have
  any: it is never on its player's port online. Checked when it is chosen (`may_stand_for`) and again at each Play
  (`online_skin`): one that no longer fits is left out for that start, with a line in main.log.
- **The fitted file.** The skin's marker file is fitted to the costume the others see (`replace.rs online_for`), or in a
  costume's place without a choice, to that costume. Where that changes the file, the overlay holds it, as the library
  has only its own. Its ids (§8.1) then begin with its own hash, not the library file's: until 2026-12-27 a skin in the
  place of a costume it was fitted to was told as the library's file, and a player with that file showed it with another
  skeleton than the skin's owner played with.
- **An extra costume.** Its `baseSlot` in `skins.json` is the chosen one. Nothing in the game had to change for it.
- **In the place of a costume.** The picked slot is then one of Project+'s own, so `skins.json`'s `replaced` has a
  `baseSlot`, and `Online/Skins` puts each replaced costume in the plugin's map as it does an extra slot. The map's entry has
  the marker of the skin's file (`SkinSlot.marker`, reserved before): these have numbers from 0x80, not their CSS slot,
  which also makes the default costume (slot 0) work. The lock-in has the chosen costume, and the player's own port
  shows the skin by its marker file.
- The waiting room, which is this machine's alone, keeps the slot the player picked (`Skins::ownCssSlot`).
- Not chosen: as before, `baseSlot`, or the replaced costume itself with no entry in the map.
- A Dolphin from before this ignores the `baseSlot` of a replaced costume: the others see the replaced one.
- **Shared skins** (§8.1): the same stored file is still found. When two players' copies are packed differently, they
  match only while both stand for the same costume, so choosing different ones there means each sees the stock costume.
- Project+ only.

## 9. Tests

- `cargo test -p ppo-skins --lib` covers:
  - the store and import
  - slots and file numbers
  - the bone and size checks
  - the C8 pictures
  - blank-stage editing, including the nested packed ARC
  - keying and the cache
  - pictures uploaded, made and reset, and the model with only its head
  - multipart reading
  - texture packs, mods looked at, and the costumes' own pictures
  - GameBanana parsing
  - the list of mods checked ahead, and which file of a mod is taken
- `harness/tests/test_skin_library.py` (slow, in game) checks that extra slots appear on the CSS
  and that a match loads the skin's file number and shows its battle portrait and stock icon, for Mario and Fox.
- `harness/tests/test_skin_thumbs.py` (slow, in game) renders pictures and asserts each shot
  takes under 3 s. It writes `run/artifacts/skin_thumbs/`.
- `cargo test -p ppo-skins --lib online` (the card's file plan, `skins.json`, pictures files),
  `cargo test -p skin_check` and `-p ppo-mod-pack`.
- `harness/tests/test_skin_online.py` (slow, in game): an own skin in a Direct and an Unranked game
  (§10.5); a switch from Project+ to Cobalt with skins in both; the card left as it is
  with a skin on; the costume the others see, for an extra costume and for a skin in the default costume's place
  (`test_own_skin_in_the_waiting_room_and_every_game`); vBrawl alone with a skin in a costume's place; `test_skin_on_a_mod.py`: the same online, on any mod; a replay of a game played in a skin. `test_skins_shared.py`: players who have the same
  skin on (§8.1), in Unranked, a room, Ranked and 2v2, and a room's watcher. `test_skin_big_online.py`: the largest skins (§11.1).
- `pages/skins/skins_page.test.tsx` (vitest) covers:
  - the list, and which skins' pictures are asked for
  - switching a skin on and the next-start mark
  - previewing and removing a skin
  - tiles and list views
  - installing from the listing and from a mod's page, one fighter's list and the search
  - the groups by fighter, and the empty library
  - an import that added nothing
  - the Verified filter, the sorts and the other filters

  The Storybook story `pages/Skins/Page` renders the page.

## 10. Packs and verification (card 2202)

### 10.1 Crates

- `crates/mod_pack` (`ppo-mod-pack`): archives, the verifier's report and sources (links). No game
  knowledge; it is meant to grow to music, stages, menus and Dolphin texture packs (`verify::Kind`).
- `crates/skin_check`: a costume file's structure, sizes and skeleton.
- `crates/skins/src/pack.rs`: the costume checks, `align.rs` the skeleton alignment.

### 10.2 Archives and licences

The launcher is GPL-3.0. Archive readers:

| Format | Reader | Licence | Notes |
| --- | --- | --- | --- |
| zip | own (`archive.rs`) | ours | zip64, CRC checked, encrypted refused |
| RAR 4 and 5 | `rar-reader` 0.1 | BSD-2-Clause | a port of libarchive's readers. It has no unRAR code: unRAR's licence forbids re-creating RAR compression from it, which the GPL doesn't allow. It can't read RAR 1.5-2.x compression |
| 7z | `sevenz-rust2` 0.29 | Apache-2.0 | LZMA/LZMA2, PPMd, BZip2, Deflate (default features off) |

Limits: 256 MB archive, 32 MB per entry, 256 MB in total, 20,000 entries, and one nested archive
deep (a wrapper around a single archive isn't counted). Only wanted entries are unpacked (.pac, .pcs, and .png pictures that aren't Dolphin
textures). A damaged entry is listed as skipped.

### 10.3 What makes a costume safe online

`pack::prepare_costume` gives each costume one of three verdicts:

- **Safe**: it passes `skin_check` (sizes within online play's, structure in bounds). Its skeleton is also byte for byte the stock costume's for
  the slot it stands in for: names, parents, flags, billboard modes, scale, rotation and translation, and the
  model's scaling rule. The order the game places the bones in (`NodeTree`) must say the same as the bones.
- **Offline only**: the game loads it, but it has another skeleton. No card to compare with also
  gives this verdict.
- **Refused**: the game can't read the file, or it is larger than the game's memory holds for the
  fighter (§11.1; one size rule, online and offline). A file that the online checks refuse but the
  game reads, such as a model whose lists sit past its declared size, is offline only (finding
  `structure`).

Findings carry codes (`tooLarge`, `skeleton`, `noCard`, `structure`, `aligned`). A client-side
skin plays online only when it is Safe. It shows on its owner's machine while the other machine
plays the base slot, so the two simulations must be the same.

**Fitting** (`align.rs fit`). Most skins are the stock model exported again from a 3D tool, or were made for
Brawl's own costume, and differ from Project+'s in what no one sees. What is stored and played is the fitted
file, and the strict check runs on it again. Fitting writes the stock costume's:

- **bone values** (flags, billboard mode, scale, rotation, translation) where the bones have the same names and
  parents. Every value must be within 0.01 + 0.1 % (translation and scale) and 0.1 degree (rotation) with no flags
  but 0x1F apart, or every bone, and any point 2 units from one, must stand within 0.05 units (a fighter is about 15
  tall) of the stock costume's. That takes in float noise, -0.0, 360 for 0 degrees, and a turn written with other
  angles. The root's scale isn't compared: the game sets the root to the fighter's size, and tools that work in inches
  leave 1/2.54 there.
- **scaling rule**: skins of Sonic, Marth, Donkey Kong and others often have rule 0 where Project+ has Maya's (2). In
  an animation that scales a bone the bones after it would stand elsewhere, and so would their hitboxes.
- **last bones**: where the skin's body has exactly the stock costume's first bones and only lacks the last ones, they
  are added (rules 3). Project+ gave Game & Watch five at the end (`HeadFront`, `Entry1` to `Entry4`), and every skin of
  him was made before that, so all were offline only. Nothing of the skin hangs on them: what Project+ draws on them
  (part of his entrance) isn't seen. They are written behind the file's names, so nothing of the skin moves; a model
  with another file behind it in its BRRES is left alone. A bone missing in the middle isn't added.
- **models**: one the stock costume lacks is left out (the water pump `WpnMarioPump`, which Project+'s Mario hasn't).
  A shadow with other bones becomes the stock costume's shadow, and so does the misc data.

**The bind matrices stay the skin's own** and aren't compared. Only the drawing of blended vertices goes by them, and
the mesh was made for them. Until rules 2 the stock costume's were written over them, which tore the mesh of skins whose
matrices differ (two Mario skins seen beside their originals in a match; some 20 mods have such matrices).

A moved face bone, bones of other names, more of them or one missing in the middle stay offline only.

**Another costume to stand for** (`pack::prepare_for_card`). A skin whose skeleton isn't the costume's its file is named
after is tried with the fighter's others, those of the same team colour first: Wario's classic outfit and biker jacket
have different bones, and so have Luigi's, Roy's and Samus's added costumes. The other players see the one it stands for.

**Stock from the disc** (`pack::CardAndDisc`). The P+ card holds only files that differ from the
disc. Fox's slots 0-5 load the disc's FitFox00-05, which are plain ARCs larger than any Fox file
on the card. Those costumes are read from Settings' disc image through DolphinTool (or an
extracted disc) for the skeleton.

### 10.4 What real skins get

Measured against the run/template-user P+ card and the NTSC disc:

| Mod | Format | Costumes | Verdict | Time |
| --- | --- | --- | --- | --- |
| Metal Mario | zip | 1 | Safe after alignment (63 bones) | 1.0 s |
| Adventure Fox | RAR | 1 | Safe after alignment (68 bones) | 2.1 s |
| Zero Suit Fox | 7z | 8 | offline only (other face bones) | 3.1 s for 8 |
| Cuphead, Mafio | RAR | 1 each | offline only (3 models where stock has 2) | <1 s |

A live sample on 2026-12-20 took the 6 most downloaded GameBanana mods of Mario, Sheik, Ike, Marth, Falco and
Wolf (36 mods, fetched by `gb:<id>`). One download broke off mid-way. The other 35 mods held 176
costumes:

- **51 safe**: 40 of them only after alignment. 12 of the 33 mods with a costume have at least one
  safe costume.
- **10 refused** by the old rule: Ike's sword model lists sit past its declared size. They are now
  offline only.
- **115 offline only**:
  - **tooLarge (96)**: mostly against the fighter's largest stock costume on the card (Marth
    1,140,896 bytes unpacked, Sheik 1,363,616) and not online play's global caps. That rule alone
    kept all 45 Marth costumes offline; §11.1 replaced it.
  - **skeleton (19)**: a moved face bone, or another model count. Skins made for vBrawl or PM have 3
    models where P+'s Mario has 2.

Most of the time goes to LZ77 packing (about 1 s per 1.3 MB plain ARC). Several costumes are packed
side by side.

### 10.5 Online with a skin only this player has

- `harness/tests/test_skin_online.py` runs a Direct game between two Dolphins. game-a has a
  GameBanana Fox skin (Adventure Fox, safe after alignment), set up the way Play does it: the
  `play_setup` example imports the skin, writes the play overlay and `Online/skins.json`. game-a picks
  extra slot 15; game-b has no skins.
- The lock-in carries costume 2 (the base slot). game-a shows the skin on its own Fox and game-b
  shows the stock costume 2 Fox. The game runs 1,474 confirmed frames with 0 checksum mismatches and
  no desync. Screenshots: run/artifacts/game-bridge/skin-online/game-a|game-b/g1-frame400.png.
- `play_overlay` kept no room on P+'s own 2 GB card, which has about 47 MB free against the 128 MB
  margin. The margin is now at most a quarter of what is free.
- The in-game gate is on by default since then (§8).

## 11. Phase 3: limits from memory, pictures, re-checks (card 2202)

### 11.1 Size limits from what the game's memory holds

Phase 2 kept a costume within the fighter's largest stock costume. That kept every Marth skin and
49 of the first 52 sample costumes offline. The limits now come from the game's heaps, measured in
P+ 3.2.1 (`harness/tests/test_skin_memory.py`, which reads `g_HeapInfos` and walks each heap's free
list in matches of four):

- **Fighter resource heap** (`Fighter{N}Resoruce`, 0x553400 = 5,583,872 bytes a port). It holds
  the fighter's costume, unpacked whole, beside its moveset, motions and effects. Each fighter's
  room is costume 0's unpacked size plus the heap's largest free block with it loaded: the least
  seen in matches of four covering all 42 P+ fighters, items off and on. The results screen keeps the match's
  heaps (same blocks). Kirby's room depends on the other fighters (copy abilities: 163,232 to
  229,696 bytes free), Knuckles' varies by about 1.3 KB with the port.
- **Network heap** (1,325,056 bytes). A stored (LZ77) costume is copied into it whole to be
  unpacked, one file at a time. Its largest free block is 1,324,928 bytes offline and 1,320,704 in
  an online match.

The rule, the same in `skin_check` and the launcher's verifier:

- stored at most `MAX_STORED` = 1,228,800 bytes (about 90 KiB of the online Network heap left);
- unpacked and with its models built (`Costume::memory`) at most `max_memory(fighter)` = the fighter's
  room less 16 KiB, rounded down to 32 bytes, and never less than what its largest stock costume takes.
  Kirby's is less 64 KiB, for fighters to copy that take more than those measured. The table is
  `FIGHTER_MEMORY` in skin_check (each with its room and largest stock); the largest is Game & Watch's
  3,690,144. (The margin was 64 KiB for all while the built model wasn't counted.)
- Larger is **refused**, online and offline (finding `tooLarge`). There is no offline-only size.

**What a built model takes** (rules 2). The game builds the model in the same heap, beside the file, and until rules 2
that wasn't counted: a Sonic skin whose file was within the limit left too little for its model, was invisible, and online
the match desynced. Read from the heap's blocks with 34 skins of Sonic, Mario, Marth and Link (matches of four, 57,000 to
500,000 bytes a model), it is:

- the position, normal and colour lists its objects use, copied whole;
- 136 bytes a matrix (`numPosNrmMtx`: the bones and every blend of them), 184 where the model maps normals to textures;
- 1,200 bytes a material;
- 0.6 to 0.95 KB more (1 KiB counted).

Shadows' models aren't in this heap. A fighter's room is therefore costume 0's file and built model plus the free
block with it loaded. Sonic has the least to spare: the largest of Project+'s own costumes leaves 22 KB.

Online dittos of stock costumes padded to within 4 KiB of these limits (`test_skin_big_online.py`), no mismatches: Sonic
(6,726 frames compared, 16 KB of the heap left), Peach (1,258, 13 to 20 KB), Ganondorf (4,852, 16 KB), Jigglypuff (2,647, 9
to 17 KB) and Kirby (3,471, 154 KB). Fitted skins from GameBanana, one a player, likewise: Mario, Marth, Link, Sonic, Yoshi,
Luigi, Samus and Roy, 556 to 7,298 frames each.

Proof, before the built model was counted (`harness/tests/test_skin_big_online.py`): the launcher's example `pad_costume` grows a stock
costume to within 4 KiB of both limits (an extra BRRES of textures no model uses: noise for the
stored size, zeros for the unpacked size), so its skeleton is the stock one and it passes as
safe. Two players pick the same fighter, each with such a skin of it, and play an Unranked game to
its end. Measured with the catalog's version (branch `skins`), where both machines load both skins;
here each machine loads its own player's, so a machine holds one such skin and a stock costume. The
confirmed checksums agreed and nothing desynced:

| Fighter | Stored (limit 1,228,800) | Unpacked (limit) | Confirmed frames compared | Fighter heap left |
| --- | --- | --- | --- | --- |
| Mario | 1,219,480 / 1,219,428 | 2,039,200 (2,042,816) | 3,185, 0 mismatches | 64,448-69,120 |
| Marth | 1,219,516 / 1,219,464 | 1,909,920 (1,913,184) | 7,298, 0 mismatches | 66,784 |
| Game & Watch | 1,219,608 / 1,219,552 | 3,119,520 (3,122,848) | 7,298, 0 mismatches | 68,864 |
| Jigglypuff | 1,219,244 / 1,219,220 | 2,640,992 (2,641,792) | 1,692, 0 mismatches | 50,048-58,080 |
| Ike | 1,219,684 / 1,219,640 | 2,200,096 (2,201,120) | 2,443, 0 mismatches | 64,608 |
| Peach | 600,352 / 600,368 | 999,488 (1,003,488) | 2,481, 0 mismatches | 61,888-69,504 |
| Sonic | 598,896 / 598,912 | 943,904 (944,672) | 909, 0 mismatches | 32,576 |
| Kirby | 234,504 / 234,528 | 599,584 (603,168) | 1,662, 0 mismatches | 194,400-194,784 |

Every Network heap had 1,320,704 bytes free in the match. Peach's, Sonic's and Kirby's stored
sizes stop at what their unpacked limit leaves for noise. Sonic's limit is his largest stock
costume (his room less 64 KiB is less), so 32 KB is left as with P+'s own costume. Jigglypuff's
room in this match was about 15 KB less than the least measured in matches of four: the 64 KiB
margin is what covers that.

What changes for players: all 96 tooLarge costumes of the phase 2 sample (Marth 44, Sheik 36,
Falco 10, Mario 6) are within the new limits; their other checks (the skeleton) still apply. On
the 13 sample mods the only costumes too large are 6 Meta Knight costumes of 2,082,048 bytes against
his 2,058,240 (his room is 2,123,776).

### 11.2 Pictures

A skin's pictures are the mod's own, at the sizes the game shows (CSS portrait 128x160, stock icon
32x32, battle portrait 96x112; §8 has the in-game pictures file). Phase 2 matched a
picture to a costume only when its name started with the costume's variant, so numbered costumes
(most packs) got none: 2 of 51 safe costumes in the live sample had any. `import::picture_kind`
and `picture_matches` now read names as words: the kind from the name (`stc`, `st`, `stock`,
`icon`, `InfStc`; `csp`, `MenSelchrFaceB`; `bp`, `portrait`, `battle`, `InfFace`) or from a folder
that names one kind only, HD versions left out; a numbered costume takes the picture with its
number (`Fox_06_CSP.png`), and the game's texture names give the slot (`InfStc.061`: CharNo*10 +
slot + 1, or CharNo*50 + slot + 1). A picture no costume matches in full goes to the one
costume whose variant has its word (`0Xcat_CSP` to `0X [CatShine]`), and to none when two do. Of several
pictures for one costume, one of the game's own size wins over the pack's larger renders.

On the 13 sample mods: 23 of 33 safe costumes have a CSP, 17 a stock icon, 21 a battle portrait.
Sizes: CSP 7.4-49.3 KB (average 40.6), stock icon 1.0-2.1 KB, portrait 7.1-8.4 KB. The 10 with
none: Adventure Fox's archive has only the costume, and Karas Knight's pictures are renders in a
separate pack. For those the page shows the costume's own pictures (§6). Not done: pictures made from the game's render for such skins.

### 11.3 The list of checked mods (§4.2)

Every fighter skin on GameBanana, 1,211 mods with 3,677 usable costumes:

| | Rules 1 (22 December 2026) | Rules 2 (23 December 2026) |
| --- | --- | --- |
| Verified: every costume plays online | 466 mods | 734 mods |
| Partly | 63 | 56 |
| Offline play only | 491 | 243 |
| Unusable | 191 | 178 |
| Costumes that play online | 1,881 | 2,832 |

- Rules 2 count a built model's memory and fit more skins (§10.3, §11.1). Two verified mods became unusable: with their
  models built, a Zelda and a Peach leave 8 to 12 KB of the fighter's memory.
- Rules 3 (2 January 2027) add a body's missing last bones (§10.3): 21 more mods play online, all five of Game & Watch's
  that have a costume in their file and the rest mostly Pikachu's. 764 of 1,207 verified, 44 partly, 222 offline only.
  Only the 286 mods with an offline-only costume were looked at again, since the rule can change no other's verdict. Online
  games with a Game & Watch pack (as an extra costume, and in the place of his file 00) and a Raichu: about 7,300 frames
  compared each, no mismatches.
- Offline only, in a sample taken by mod: about two thirds have a bone moved, renamed or in another place, a quarter another
  number of bones, the rest other models.
- Unusable: mostly mods without a costume of a fighter the game has (added characters, alternate forms, texture-only), the
  rest over the memory limit.
- One mod isn't checked: its file is gone (404).
- A full run downloads 6.3 GB and took 8 minutes (55 for the first, on a PC that was also running tests). A later one takes 45 s
  at most to read GameBanana's lists, then only the new and changed mods.
- `checked.json` is 150 KB, 43 KB as gzip.

### 11.4 Fixes

- Skins checked again (§4): a skin added before a card or disc was set stayed offline only.
- A download whose host sends nothing for 30 s is given up; it waited for ever before.
- Battle portraits and stock icons go by CharNo * 50 (`Fighter::picture`). They were read and written by the
  cosmetic id, which for most from Zero Suit Samus on is another fighter's number: a Ness skin without pictures had
  Bowser's on the page, and in a match a skin's own never showed for most fighters.
