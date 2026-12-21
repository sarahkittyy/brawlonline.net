# Skins library

The Skins tab's own costumes: install a skin from a file or from a listing, keep it in a library,
turn it on or off, and play it in Project+ as an extra CSS slot. Each skin in the library has a
picture the game renders. Branch `skins-library` (card 2202), built on `skins-preview`
(docs/design/skins.md). Not on main and not released.

Sharing skins with opponents online is a separate piece of work (the SYNC branch). §8 lists what it
needs from this one.

## 1. Decisions

| Question | Decision |
| --- | --- |
| Where skins come from | A file the player picks (.zip, .pac, .pcs), or the Install tab's listing. The listing is GameBanana's key-less `apiv11`, behind a trait (`listing.rs` `SkinListing`), so another source or our own curated directory can replace it. |
| What is stored | The costume file LZ77-packed (a plain ARC is packed like the game's own) and, when only float noise kept its skeleton off the stock one's, aligned with it (§10.3); named by the SHA-256 of what is stored, plus the CSS portrait, stock icon and battle portrait PNGs the pack had. |
| How the game gets them | An SD card overlay (`Dolphin.Core.WiiSDCardOverlay`) that the Play Dolphin boots with. The player's card is never written. |
| Which slots | New slots appended after the card's own slots in Masquerade's list. Each one loads a file number the card does not use (§3). |
| When changes apply | The next time the game starts. The overlay is read at boot. |
| Pictures | Rendered by the game itself, keyed out, and cached as PNGs (§5). The live view stays as the detail view. |
| Builds | Project+ only for now. §7 covers BrawlEx and vBrawl. |

## 2. Store (`crates/skins/src/library.rs`)

- `<userData>/skins/library/<sha256>.pac` is the costume as imported. This can be LZ77 0x10 or
  0x11, or a plain ARC. An uncompressed ARC loads fine from the card; this was checked in game.
  The SHA is of these bytes, which are the bytes the game loads.
- Optional pictures: `<sha256>.csp.png`, `.stc.png` and `.bp.png`.
- The manifest is `<userData>/skins/library.json`: `{ "v": 1, "skins": [LibrarySkin…] }`. If the
  manifest is damaged, it is moved aside to `library.json.bad` and the library starts empty.
- `LibrarySkin` (camelCase) has these fields:
  - `sha256`, `size`, `build`
  - `fighter`: Masquerade's cosmetic id
  - `kind`: gmCharacterKind
  - `baseSlot`: the CSS slot of the build's own list that the skin stands for. It gives the team
    colour and is the fallback for anyone without the file.
  - `slot` and `fileNo`: set only while the skin is enabled, and local to this machine
  - `enabled`, `name`, `source` (`file` or `gamebanana` with mod id, file id and page), `addedAt`
  - `checks` (§4), `hasCsp`, `hasStc`, `hasBp`
- Importing (`import.rs`):
  - Reads zip archives (stored and deflated entries), checking each entry's CRC, and finds `Fit<Name>….pac`
    costumes.
  - Skips a fighter's other files: moveset, motions, effects, Kirby hats, alternate models
    (Spy, Dark, Fake), entry, result and Final Smash files.
  - When an archive has one version of a costume per build, it keeps the Project+ one. The folder
    and file words decide which is which, with vBrawl/Brawl versions last.
  - Matches pictures to costumes by name. When there is only one costume, the only picture of
    each kind goes with it.
  - Limits: 64 MB for a picked file or a download, 32 MB unpacked for one entry, 2048² for a
    picture.
  - .rar and .7z are refused with a message. Many GameBanana packs are .rar, and in the listing
    those files are marked as not readable.

## 3. Slots and file numbers (`extra_slots.rs`)

Project+ has 44 Masquerade lists, `pf/info/costumeslots/<cosmetic:02>.masq`. Each is a series of
(team colour, file number) pairs ending at colour 0x0C, at most 50 slots. A slot loads
`pf/fighter/<folder>/Fit<Name><NN>.pac`.

- Each enabled skin of a fighter appends one pair in `addedAt` order. The pair's colour is the
  base slot's, so the slot is `card list length + index`. Mario on 3.2.1 has 18 slots, which
  leaves 32 free.
- The file number is one the card does not use for that fighter: no Fit file, not in its list,
  and not in its companions' lists. Numbers start at 50 and go up to 99. Two fighters are
  different:
  - **Wario**: 6..11 when the base is the classic suit, otherwise 48..99 without numbers where
    n % 16 == 15.
  - **Game & Watch**: one model per range of numbers, so a whole free range (30 or 40) is used,
    which allows at most two extra slots.
- Files that follow a costume's number are copied from the base slot under the new number:
  Kirby's hat of the fighter (when the card has numbered hats), and the partner's costume (Sheik
  for Zelda and back, Zero Suit Samus, Wario-Man, Giga Bowser). The game waits for good on a file
  it can't open.
- The overlay also carries:
  - the CSP brres with one texture per new slot
  - `InfFace<n>.brres` (battle portrait)
  - the stock icon in `StockFaceTex.brres`
  These are encoded C8 with an RGB5A3 palette. Direct RGB5A3 made a 9 KB InfFace, and the game
  froze while loading the match: its buffer holds about 3.5 KB per portrait. When a skin has no
  picture, the base slot's own picture is copied.
- Slots and numbers are recomputed from the manifest and the card each time the game starts.
  They are never sent anywhere (§8).

The overlay is read-only, so anything the game writes to the card during that boot is lost:
offline saves, replays and stage builder stages. Today only the Play Dolphin gets it, and only
when at least one skin is enabled.

## 4. Checks (`costume_check.rs`)

These run on import, against the stock costume of the base slot on the player's card.

- **Bones**: names, parents, and the bind pose's scale, rotation and translation are compared
  with the stock costume's. The result is `same`, `different` or `unknown` when there is no stock
  costume. A skin whose skeleton is different would animate as a bent mesh.
- **Size**: `fits` is true when the costume unpacks to at most its fighter's limit,
  `skin_check::max_unpacked` (§11.1: what the fighter's resource heap leaves beside the fighter's
  own files, measured). The same limit holds online and offline, on the server and in brawl-pack.
- A skin that fails either check stays in the library, marked as not usable, and can't be
  enabled. `set_enabled` refuses it, so the overlay only ever carries skins that passed.
- **Checked again** (`Library::recheck`): the checks keep the rules they were made under
  (`rules`, `CHECK_RULES`) and what the skeleton could be compared with (`basis`: nothing, the
  card, the card and the disc). Opening the library (the page's list) and Play check again the
  skins made under older rules and those that waited for a stock costume when the card or the disc
  is there now. An own skin the stock skeleton now aligns is kept aligned (new sha256, its
  pictures moved along); a catalog skin keeps its bytes. A skin now refused is turned off. Each
  skin is checked once per rules and basis.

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
- Rendering waits while the render queue (replay and clip videos) or the live preview is busy.

Measured with `harness/tests/test_skin_thumbs.py`, 1280×720 at IR 2:

| | |
| --- | --- |
| First picture after launch | 2.8 s |
| Each further skin, pick to frame | 0.59–0.67 s |
| Key + PNG encode | 8–12 ms |
| PNG at 192×240 | 45–48 KB |
| Dolphin working set | 710 MB (peak 716) |
| Blank-stage overlay, first build (release) | 16.9 s, then cached per card file |

So a library of 30 skins takes about 20 s, once.

The cache is `<userData>/skins/thumbs/<sha>.png`, limited to 32 MB, which is about 700 pictures.
The least recently used pictures go first, and a read refreshes a picture's time. Removing a skin
removes its picture.

The live view stays as the detail view. Clicking a picture starts it for that skin, and a close
button stops it, so the 700 MB Dolphin runs only while someone is looking.

## 6. The page (`pages/skins/skins_library.tsx`)

- **Downloaded** (the default tab) shows every skin, grouped by fighter.
  - Each skin has its picture, an on/off switch and a remove button.
  - A skin that failed a check shows a blocked icon with a tooltip instead of the switch.
  - Until a picture is ready, a spinner shows. If no picture can be made, the fighter's icon
    shows.
- **Install** lists the selected fighter's GameBanana skins, most downloaded first, with a Newest
  toggle. Each item has an "open in browser" button and an Install button. Mods already in the
  library show "Installed".
- Tiles or list view; import is an icon button.
- Both tabs use `VirtualGrid`, so only the rows in view are in the DOM. Pictures are requested for
  those rows only, and the listing loads more pages on scroll. The listing's images use
  `loading="lazy"` and only come from `images.gamebanana.com`.
- **Apply on next start**: changing a switch shows a restart icon. Its tooltip is the existing
  add-ons string for a change that applies at the next start. Nothing restarts a running game.

## 7. Other builds

- **BrawlEx builds (Cobalt, REX, Raturdays)** have no Masquerade:
  - Costumes are listed in `CSSSlotConfig` (142/160/165 files) and `CosmeticConfig` (105/130/135).
  - Portraits are in `char_bust_tex` (102/159/165).
  - Free slots there mean appending to a fighter's CSSSlotConfig costume list and using a free
    costume id. The CSP, BP and stock pictures go into BrawlEx's per-slot files, not one brres
    per fighter.
  - The overlay and checks are the same; the slot adapter is new.
- **vBrawl and the disc** have Brawl's fixed slots and no list to extend. The options are:
  - replace a slot's file (the player picks which), or
  - add a code like Masquerade's.
  Replacing is simple, but the skin then shows in place of a stock colour.
- **Skeletons** differ between builds for some fighters, for example Pikachu, Game & Watch,
  Charizard and ZSS (research/09-skins.md §12). Checks compare against each build's own stock
  costume, so a skin is per build. The import's build ranking already prefers the Project+
  version of a pack.

## 8. With SYNC (shared skins)

- **Gate**: the Play overlay was off unless `PPO_SKINS_IN_GAME=1`, while a player who picked an
  extra slot online would have put a local file number (50+) in the match setup. It is on now
  (`PPO_SKINS_IN_GAME=0` turns it off), as SYNC's plugin does what the overlay waited for (§10.7):
  - the lock-in carries the stock slot an extra slot stands for, never the slot or file number
  - the skin goes to the owner's own port through a marker file only that machine has
  - a catalog skin reaches another machine only when it has the file; otherwise the stock slot
- Replays and spectating get the stock slot: the match setup only ever has it.
- `Library` can implement SYNC's `SkinSource`. `enabled(build)`, `skin_for_slot` and
  `skin_for_file_no` give what the match setup needs.
- There is one overlay per boot. If SYNC adds files of its own to the Play overlay, it adds them
  to the file list that `library_setup::play_overlay` builds before the overlay is written.

## 9. Tests

- `cargo test -p ppo-skins --lib` covers:
  - the store and import
  - slots and file numbers
  - the bone and size checks
  - the C8 pictures
  - blank-stage editing, including the nested packed ARC
  - keying and the cache
  - multipart reading
  - GameBanana parsing
- `harness/tests/test_skin_library.py` (slow, in game) checks that extra slots appear on the CSS
  and that a match loads the skin's file number.
- `harness/tests/test_skin_thumbs.py` (slow, in game) renders pictures and asserts each shot
  takes under 3 s. It writes `run/artifacts/skin_thumbs/`.
- `pages/skins/skins_library.test.tsx` (vitest) covers:
  - the list, and which skins' pictures are asked for
  - switching a skin on and the next-start mark
  - previewing and removing a skin
  - tiles and list views
  - installing from the listing
  - an import that added nothing The Storybook story
  `pages/Skins/Library` renders the page.

## 10. Phase 2: packaging, verification, catalog (card 2202)

### 10.1 Crates and tool

- `crates/mod_pack` (`ppo-mod-pack`): archives, the verifier's report, bundles and sources. No
  game knowledge; it is meant to grow to music, stages, menus and Dolphin texture packs
  (`verify::Kind`).
- `crates/skins/src/pack.rs`: the costume checks and bundles, `align.rs` the skeleton alignment.
- `brawl-pack` (`crates/skins/src/bin/brawl-pack.rs`): the same code on the command line, for
  seeding a catalog and scripts:
  `brawl-pack <gb:ID | GameBanana / Brawl Mart / MediaFire / Dropbox / Drive link | file>... --card
  <sd.raw> [--disc <image or extracted folder> [--dolphin-tool <exe>]] [--out <dir>] [--name] [--author] [--json]`.
  It writes `<fighter>-<name>-<sha8>.bundle` for each safe costume and `report.json`.

### 10.2 Archives and licences

The launcher is GPL-3.0. Archive readers:

| Format | Reader | Licence | Notes |
| --- | --- | --- | --- |
| zip | own (`archive.rs`) | ours | zip64, CRC checked, encrypted refused |
| RAR 4 and 5 | `rar-reader` 0.1 | BSD-2-Clause | a port of libarchive's readers. It has no unRAR code: unRAR's licence forbids re-creating RAR compression from it, which the GPL doesn't allow. It can't read RAR 1.5-2.x compression |
| 7z | `sevenz-rust2` 0.29 | Apache-2.0 | LZMA/LZMA2, PPMd, BZip2, Deflate (default features off) |

Limits: 256 MB archive, 32 MB per entry, 256 MB in total, 20,000 entries, and one nested archive
deep. Only wanted entries are unpacked (.pac, .pcs, and .png pictures that aren't Dolphin
textures). A damaged entry is listed as skipped.

### 10.3 What makes a costume safe online

`pack::prepare_costume` gives each costume one of three verdicts:

- **Safe**: it passes `skin_check`, the same source the server and every receiver run (sizes within
  online play's, structure in bounds). Its skeleton is also byte for byte the stock costume's for
  the slot it stands in for.
- **Offline only**: the game loads it, but it has another skeleton. No card to compare with also
  gives this verdict.
- **Refused**: the game can't read the file, or it is larger than the game's memory holds for the
  fighter (§11.1; one size rule, online and offline). A file that the online checks refuse but the
  game reads, such as a model whose lists sit past its declared size, is offline only (finding
  `structure`).

Findings carry codes (`tooLarge`, `skeleton`, `noCard`, `structure`, `aligned`). A client-side
skin plays online only when it is Safe. It shows on its owner's machine while the other machine
plays the base slot, so the two simulations must be the same.

**Alignment** (`align.rs`). Most skins re-export the stock model from a 3D tool, which writes the
same bones with float noise:

- 1e-6 in the matrices, and up to a few thousandths in a translation
- -0.0 for 0.0
- 360 for 0, and -180 for 180 degrees
- the 0x1F "fixed transform" flags recomputed

Strict equality made almost every real skin offline only: Metal Mario had 182 -0/0 floats, a
360-degree rotation and 5 bones with other flags. Alignment writes the stock costume's bone
records (flags, SRT, matrices) into such a skin, and the strict check then runs again. It applies
only when all of these hold:

- the models, bone names, parents and billboard modes are the stock's
- no flags other than 0x1F differ
- every value is within 0.01 + 0.1 % (translation and scale) and 0.1 degree (rotation)

A moved face bone or another model count stays offline only. `skin_check` is unchanged (strict):
what is stored, shared and bundled is the aligned file.

**Stock from the disc** (`pack::CardAndDisc`). The P+ card holds only files that differ from the
disc. Fox's slots 0-5 load the disc's FitFox00-05, which are plain ARCs larger than any Fox file
on the card. Those costumes are read from Settings' disc image through DolphinTool (or an
extracted disc) for the skeleton.

### 10.4 Bundle

A stored zip written byte for byte the same every time:

- `bundle.json`: `v` 1, `type` "costume", `build` "pplus", `fighter` (cosmetic id), `baseSlot`,
  `name`, `author`, `source` (`{kind: gamebanana|brawlMart|url|file, ...}`, the provenance a backup
  keeps instead of the files), `path`, `files` (role: name, sha256, size) and `check` (tool
  version and the full report)
- `costume.pac` (as the game loads it)
- `csp.png` (at most 128x160), `stc.png` (32x32) and `bp.png` (96x112) when the mod had them
- `thumb.png`: the game's own render, made at Approve

`bundle::read` checks every hash and size, and that no file is unlisted.

Measured with brawl-pack against the run/template-user P+ card and the NTSC disc:

| Mod | Format | Costumes | Verdict | Bundle | Time |
| --- | --- | --- | --- | --- | --- |
| Metal Mario | zip | 1 | Safe after alignment (63 bones) | 556.6 KB | 1.0 s |
| Adventure Fox | RAR | 1 | Safe after alignment (68 bones) | 530.5 KB | 2.1 s |
| Zero Suit Fox | 7z | 8 | offline only (other face bones) | - | 3.1 s for 8 |
| Cuphead, Mafio | RAR | 1 each | offline only (3 models where stock has 2) | - | <1 s |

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

The 51 bundles are 93.5-852.0 KB (median 535.2 KB), 28.5 MB in all. Most of the time goes to LZ77 packing (about 1 s per 1.3 MB plain ARC). Several costumes are packed
side by side.

### 10.5 Catalog, requests, Approve

`catalog.rs` `CatalogClient` is the seam to the accounts server's catalog, which the SYNC side
wires. Until then it is `NoCatalog`, which lists nothing and errors on everything else. The calls:

- `list(build, fighter, page)`
- `item(id)`: the item and its costume and pictures
- `request(url, fighter)`
- `requests()` and `reject(id)`: admins
- `publish(bundle, request)`: admins

Endpoints:

- `skins_listing` and `skins_listingInstall` take `source` (`catalog`, `gamebanana`, `brawlMart`).
  A catalog install goes through `Library::add_catalog`, which checks the costume again.
- `skins_importLink` installs a link.
- `skins_request` asks for a skin to be added.
- `skins_requests` and `skins_requestReject` list and reject requests.
- `skins_approve` handles Approve. It fetches the link into the admin's library (aligned and
  checked like any import), renders each safe costume's thumbnail (at most a minute), packs it,
  publishes it, and answers with what was published and what is offline only.
- `skins_pack` writes bundles to `<userData>/skins/bundles` without publishing.

Thumbnails for catalog skins are rendered once, at Approve, and shipped in the bundle (decision:
render and ship a picture, so no player's launcher renders catalog skins).

### 10.6 The page

- Install has a source switch: Brawl Online (the catalog, first), GameBanana and Brawl Mart. The
  outside sources show the client-side mark (a person icon, "Only you see it."). They also have a
  Request button on each entry (a globe icon) and a link field with Install.
- Downloaded marks catalog skins with a globe and others with the person icon. A usable skin that
  isn't safe online gets a no-Wi-Fi icon ("Offline play only.", reused).
- Admins get a Requests tab. Each row shows the fighter, the link and how many asked, with Accept
  (Approve) and Decline. After Accept, the row shows the counts published and offline only.
- New strings: "Only you see it." and "Request". The others are reused: Link, Requests, Accept,
  Decline, Offline play only., Install, Installed, Newest.

### 10.7 Online with a skin only this player has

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
49 of the first 52 seeded costumes offline. The limits now come from the game's heaps, measured in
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

The rule, the same in `skin_check` (server and launcher), the launcher's verifier and brawl-pack:

- stored at most `MAX_STORED` = 1,228,800 bytes (about 90 KiB of the online Network heap left);
- unpacked at most `max_unpacked(fighter)` = the fighter's room less 64 KiB, rounded down to 32
  bytes, and never less than its largest stock costume. Kirby's is its largest stock costume
  (603,168). The table is `FIGHTER_MAX_UNPACKED` in skin_check (each with its room and largest
  stock); the largest is Game & Watch's 3,122,848.
- Larger is **refused**, online and offline (finding `tooLarge`). There is no offline-only size.
- The server refuses to publish a costume above its fighter's limit (`bad_manifest`).

Proof (`harness/tests/test_skin_big_online.py`): the launcher's example `pad_costume` grows a stock
costume to within 4 KiB of both limits (an extra BRRES of textures no model uses: noise for the
stored size, zeros for the unpacked size), so its skeleton is the stock one and it passes as
safe. Two players pick the same fighter, each with such a skin of it that both machines have
(catalog ids 5 and 6), and play an Unranked game to its end. Both machines load both skins (the
marker tags and P+'s loader path show it); the confirmed checksums agree and nothing desyncs:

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
the 13 seed mods the only costumes too large are 6 Meta Knight costumes of 2,082,048 bytes against
his 2,058,240 (his room is 2,123,776).

### 11.2 Pictures

The bundle's pictures are the mod's own, at the sizes the game shows (`csp.png` 128x160,
`stc.png` 32x32, `bp.png` 96x112; SYNC turns them into the in-game pictures file). Phase 2 matched a
picture to a costume only when its name started with the costume's variant, so numbered costumes
(most packs) got none: 2 of 51 safe costumes in the live sample had any. `import::picture_kind`
and `picture_matches` now read names as words: the kind from the name (`stc`, `st`, `stock`,
`icon`, `InfStc`; `csp`, `MenSelchrFaceB`; `bp`, `portrait`, `battle`, `InfFace`) or from a folder
that names one kind only, HD versions left out; a numbered costume takes the picture with its
number (`Fox_06_CSP.png`), and the game's texture names give the slot (`InfStc.061`: CharNo*10 +
slot + 1, or cosmetic*50 + slot + 1).

On the 13 seed mods: 23 of 33 safe costumes have a CSP, 17 a stock icon, 21 a battle portrait.
Sizes: CSP 7.4-49.3 KB (average 40.6), stock icon 1.0-2.1 KB, portrait 7.1-8.4 KB. The 10 with
none: Adventure Fox's archive has only the costume, and Karas Knight's pictures are renders in a
separate pack. Not done: pictures made from the game's render for such skins.

The catalog listing shows a skin's CSP on its tile when it has no thumbnail rendered at Approve
(the staging seed's skins have none).

### 11.3 Staging fixes

- Skins checked again (§4): a skin added before a card or disc was set stayed offline only.
- The library's tabs keep whole labels (the toolbar wraps); without the game's icons the fighter
  grid is a wrapping row of name tags.
- brawl-pack (and so the seed) fetches up to 4 sources at once and tries a failed fetch once
  more; the seed builds it in release. Timed on the seed's 13 mods, one at a time, release: 505 s,
  of which about 461 s downloading, 43 s checking and packing, 0.5 s reading archives; one 43 MB
  mod took 292 s alone. With 4 at once the run is about as long as its slowest download.
