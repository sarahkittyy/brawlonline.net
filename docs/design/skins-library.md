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
| What is stored | The costume file exactly as imported, named by its SHA-256, plus the CSS portrait, stock icon and battle portrait PNGs the pack had. |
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
- **Size**: `fits` is true when the unpacked costume plus the fighter's resident files (moveset,
  MotionEtc) fit the fighter's resource block (0x553400) with 240 KB kept free. Costumes above
  16 MB unpacked are not taken at all.
- A skin that fails either check stays in the library, marked as not usable, and can't be
  enabled. `set_enabled` refuses it, so the overlay only ever carries skins that passed.

The SYNC branch's own check is stricter on size (the fighter's largest stock costume). It can be
added as a "works online" filter where the two meet.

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

- **Gate**: the Play overlay is off unless `PPO_SKINS_IN_GAME=1`. With it on, a player who picks
  an extra slot online puts a local file number (50+) in the match setup. An opponent without that
  file would load a missing costume and desync.
- The overlay can be turned on once the plugin does the following:
  - sends `{fighter, baseSlot, sha256}` for an extra slot, never the slot or file number
  - plays `baseSlot` for anyone who doesn't have the file
  - maps a delivered skin to the file number the receiving machine gave it
- Replays and spectating have the same problem: a replay records file numbers. Its playback needs
  the same overlay, or the mapping.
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
