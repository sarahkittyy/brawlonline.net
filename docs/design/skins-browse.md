# Skins page: a page of its own for browsing, and a preview without Dolphin

Status: the page (§2, step 1 of §5) is built, 2026-12-22 (board card 2343); what it is now is in
`skins-library.md` §6. The viewer without Dolphin (§3) and the ranged fetches are not: a skin's page has the live
Dolphin preview, started by a button, and texture packs are the page's third tab. Design, mockups and a renderer
prototype are of 2026-12-21 (board card 2231). It builds on branch `skins` (d6fc15c00) and its docs there: `docs/design/skins.md` (the page and the Dolphin
preview), `skins-library.md` (installing, checks, thumbnails) and `skins-sync.md` (skins online).

The first version of the feature is the player's own skins only (branch `skins-client`, `skins-library.md`; board
card 2305). For it, this design loses what belongs to the catalog: the Requests tab, the Brawl Online source, the
globe mark, Show Skins and Skin Cache. `skins-sync.md` and the catalog itself are on branch `skins`. Without those
two settings Settings > Skins would hold only Project+ HD textures, so they are a tab of the page.

Mockups, data and the prototype are not in git:
- `run/design/skins-browse/skins.html` (`?v=browse|picker|detail|downloaded`; `render.sh` writes `out/*.png`),
  using real GameBanana listings and screenshots (`data/`) over a staging shot of the launcher.
- `run/design/skins-browse/out/viewer-sheet.png`: the prototype's renders of 12 costumes.
- `run/design/skins-browse/noclip-fighter-viewer.patch`: the prototype, against noclip.website 2cebac2.
  The working copy is in `run/scratch/c2231` (`noclip/`, the fighter files in `fighters/`, `cdp.mjs`/`shots.sh` to
  screenshot a scene with headless Edge).

## 1. What is wrong now

The Skins tab on branch `skins` puts everything in one 775 px column, between the sidebar and the social rail:
a 7 x 6 fighter grid, the slot buttons 1-15, the live preview, the library (Install, Downloaded, Requests) and
Project+ HD textures. The Install list gets what is left, which is two tiles per row. You must pick a fighter
before anything shows. There is no list across fighters and no search.

The preview is a second Dolphin running a made-up match: about 1 GB of RAM, 3.6 s to the first picture warm and
about 9 s cold, and about 5% of a core while open. The library's thumbnails come from another pass of that Dolphin.

## 2. The page

The Skins page has three tabs across the full content width and nothing else on the page. The labels are the ones
the branch already has:

- **Install** (the default): browse and install skins.
- **Downloaded**: the player's skins.
- **Requests**: admins only, unchanged.

The import button (Import file) stays at the right end of the tab bar. Project+ HD textures moves to
Settings > Skins, next to Show Skins and Skin Cache. The fighter grid, the slot buttons and Try a costume file
leave the page. A skin's costumes are listed on its own page (§2.2). A file is tried by importing it and opening
its page.

### 2.1 Install (`out/browse.png`, `out/picker.png`)

A filter row, then a grid.

- **Fighter**: a button with the fighter's stock icon and name. It opens a popover with All and the 42 stock
  icons. All lists every fighter's skins: GameBanana's parent category Costumes (10131, 1,526 mods on 2026-12-21)
  instead of one fighter's category. That category also holds costumes for fighters from other builds (Cloud),
  so only P+ fighters' subcategories are shown.
- **Source**: Brawl Online / GameBanana.
- **Sort**: Newest, as now (the listing's Popular sort needs its word reviewed before it shows).
- **Search**: GameBanana's `apiv11/Util/Search/Results?_sModelName=Mod&_idGameRow=5678&_sSearchString=` (checked:
  "shrek" answers Human Shrek, Shrek, Puss in Boots). `Mod/Index` ignores `_sSearchString`.

The grid has 3 columns at the default window and adds columns as the page widens (minimum card width 220 px).
A card shows a 16:9 picture, the name, the author, the likes and who sees the skin. The person icon means only you
see it (an outside site's skin). The globe means everyone in the match sees it (a Brawl Online catalog skin).
GameBanana's cards use the site's own screenshots, which is what their authors chose to show. Hovering
a card steps through its screenshots and shows Install. Catalog cards show our render (§3). The list loads a page
at a time as it scrolls, as now.

### 2.2 A skin's page (`out/detail.png`)

Clicking a card opens the skin's page in place, with a back arrow to the list.

- **Left**: the viewer. It shows the costume in 3D in its idle animation: drag to turn, a pause button and a turn
  button. Under it is a strip with the 3D view first, then the site's screenshots.
- **Right**: the name (a link to the mod's page, with the open icon beside it), the author (a link to theirs), the
  likes and Install. Under them is the list of the mod's costumes, each with its render and its verdict: the person
  icon, the globe, or the block icon with "Can't be used with this fighter."

To show 3D and verdicts before Install, the page needs a costume's bytes, not the whole archive. The curator idea
in research/09-skins.md §12 applies here. Read the zip's central directory with an HTTP Range request
(GameBanana's file host and GitHub answer 206), then fetch only the `Fit<Char>NN.pac` entries. A costume is
0.1-1.2 MB, and an archive can be up to 43 MB (Karas Knight, skins-library.md). brawl-pack's check runs on the same
bytes, so the verdicts are ready when the page is. A rar or 7z archive can't be read by range. For those, the page
shows the screenshots until Install.

### 2.3 Downloaded (`out/downloaded.png`)

Skins are grouped by fighter, and only fighters that have skins are listed. Each tile shows its render, its name,
the who-sees icon and a switch: on means the skin is an extra costume on the character select screen from the
next game start, as now. A tile opens the skin's page.

## 3. A preview without Dolphin

The launcher draws the costume itself with WebGL2, in its own webview, from the game's own files:

- the costume (`Fit<Char>NN.pac`)
- the fighter's motion (`Fit<Char>MotionEtc.pac` or `Fit<Char>Motion.pac`) from the player's card, or the disc
  when the card doesn't change it

The drawing code is noclip.website's BRRES and GX code (MIT). It emulates the GameCube/Wii GPU's TEV pipeline,
which is what Dolphin emulates too. So materials use the game's own shader setup, not a guess at it.

### 3.1 The prototype

`run/design/skins-browse/out/viewer-sheet.png` shows 12 renders. Five are stock P+ costumes: Mario, Olimar,
Peach, Snake 03 and Pit 01. Game & Watch 00 is stock too. The rest are GameBanana costumes from the staging
catalog: two Marths (Smash 3C Brawl Marth, Brawl Marth Expansion Pack), Smash 3C Armored Ike, Smash 3C Solid Snake,
Bulbimar and Iridiscent Suit Olimar. All draw textured and lit, in their Wait1 idle, looping. Marth's and Ike's
swords, Pit's bow and Olimar's antenna and helmet show.

noclip is written for other Wii games. Brawl's fighters needed four fixes in it (all in the patch):

1. **VIS0**: a bone missing from the animation's visibility track was hidden. It should keep the bone's own flag.
   This was why most fighters showed only a head.
2. **Baked rotation tracks**: at the clamp frame of a play-once animation, the code read one keyframe past the end
   and got NaN rotations. Mario's legs and arms vanished.
3. **CHR0 "use model" flags**: a missing scale, rotation or translation track should take the bone's rest value,
   not 1 or 0.
4. **0xFFFF matrix slots**: a draw keeps the matrix the previous draw loaded into that slot, as the GPU does.
   BrawlBox-made costumes rely on this.

Brawl's own code also does two things for fighters that the viewer has to copy:

- The idle animation loops. The file says to play it once.
- Game & Watch's colour comes from his costume's `FitGameWatchColorAnim` CLR0, held at the frame for his costume.
  With that, he renders flat black with his outline.

Cost: about 0.2 s from the files to a posed fighter (a debug build, Marth with a 3.3 MB motion file). About 110 MB
of JS heap is the whole noclip app with every game's code. The preview Dolphin uses about 1 GB and takes 3.6-9 s.

### 3.2 The earlier attempt, and what is still wrong

skins.md §1 gives three reasons a viewer outside the game was dropped: missing props, fighters drawn by effects,
and Game & Watch. Where each stands now:

- **Props** in the idle pose are part of the costume's model: swords, bows, Pikmin antennae. They show. Articles
  such as Game & Watch's items are separate models in the costume file. The game draws them only
  when a move uses them, so a preview should not draw them, and the prototype doesn't.
- **Game & Watch** renders correctly with his CLR0 (above).
- **Still wrong in the prototype:**
  - Peach shows her frying pan, and Game & Watch shows an extra item at his hand. The fighter's moveset
    (`Fit<Char>.pac`) says which bone groups are visible by default (BrawlBox shows this as Model Visibility). The
    viewer must read that table instead of drawing every group.
  - The lighting is a key light and a rim light I picked. The game lights fighters with the stage's light set
    (SCN0). One stage's light set should be used for every render.
  - Blinking and expressions: Wait1's PAT0 and VIS0 are bound, but they are not checked per fighter.
- **Not checked yet:**
  - all 42 P+ fighters, including Zelda/Sheik, Samus/ZSS, Ice Climbers (two fighters) and Pokémon Trainer
  - the Pikmin following Olimar, which the prototype doesn't draw
  - other builds (Cobalt, REX)
  - Linux WebKitGTK's WebGL2 with the launcher's GPU settings (`DISABLE_DMABUF` / `FORCE_SHM`, Settings'
    hardware switch), where WebGL may fall back to software

The way to finish: render every P+ fighter's stock costume in both the viewer and the game, and compare. The
thumbnail Dolphin can make the game's pictures one last time.

### 3.3 In the launcher

- Bring only the parts the viewer needs into the launcher's renderer: noclip's `rres/` (BRRES parsing and MDL0
  drawing), `gx/` (TEV materials) and the WebGL2 side of `gfx/`. Keep the MIT notice. GX texture decoding is in
  noclip's Rust support crate, built to wasm. The launcher's `brawl_assets` crate already decodes GX textures in
  Rust, so either can be used.
- The Rust side reads the files from the card (the existing FAT32 reader) and the disc, and hands the page the
  costume and motion bytes.
- Thumbnails come from the same renderer drawing off screen, cached as PNGs. They replace the thumbnail Dolphin
  (skins-library.md §5) and the catalog's thumbnails rendered at Approve.
- The pictures in a match are unchanged: the CSP, stock icon and battle portrait in the pictures file
  (skins-sync.md §10) still come from the mod's PNGs.

## 4. Words

The mockups use only the branch's existing strings: Install, Downloaded, Requests, Import file, Open in your
browser, Newest, Search, All, "Only you see it." and "Can't be used with this fighter." Fighter names, skin names,
authors and counts are data. Nothing new is written. A second sort (most liked or most downloaded) would need a
new word, so it is left out.

## 5. Order of work

1. **The page** (no renderer change): full-width tabs, the filter row with the fighter popover, search, the grid
   of site screenshots, the skin's page with its screenshots, the Downloaded grouping, HD textures to Settings.
2. **The viewer**: the port, the four fixes, default visibility from the moveset, a stage light set, and every P+
   fighter compared with the game.
3. **Ranged fetches** of costume entries, for 3D and verdicts before Install.
4. **Removing** the preview Dolphin and the thumbnail Dolphin (preview_service.rs, thumbnail_service.rs, Dolphin's
   preview mode and LiveView) once step 2 matches the game.
