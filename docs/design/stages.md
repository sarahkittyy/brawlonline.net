# Stages tab: stage skins on a game's stages

Status: built 2026-12-23 as the Skins page's Stages tab (board card 2408). Project+ first; since 2026-12-24
every Brawl build whose card has stage lists (vBrawl, Cobalt X, REX, Raturdays, Combo Mode; bug report #1032) and Brawl Minus, in
Dolphin and in EmissaryRecomp. The files reach the game with the skins, in the same SD card overlay (`skins-library.md` §7.1).

Code: `launcher/src-tauri/crates/stages` (reading, checks, repairs, library, endpoints), `app/src/{stages_tab,skin_cards}.rs`,
`crates/skins` (GameBanana's lists `listing.rs`, checked lists `checked.rs`, the page's one import `bring_in.rs`, the live
preview `preview_service.rs`), `crates/check_mods/src/stages.rs`, `launcher/src/renderer/pages/stages`.

## 1. Stages and layouts (`layouts.rs`)

One place on Project+'s stage select has up to six stages: the plain one, and others picked by holding L, R or Z. Each is
a **layout** here.

- `pf/stage/stageslot/<id>.asl` lists a slot's layouts: the buttons, and the name of a `.param`.
- `pf/stage/stageinfo/<name>.param` names the stage's file (+0x1C), its code (`.rel`, +0x20) and its music list (+0x18).
- `pf/stage/melee/STG<name>.pac` is the stage. Some have several files, one for each time of day (`_00_MORNING`), and
  the code takes one of them.
- P+ 3.2.1 has 260 layouts with a file on the card that matches are played on. The few whose file is the disc's aren't
  offered, nor are the controls' test and the results screen.

A stage file is an ARC with two entries that count: the stage's own ARC (packed), and its effects. The stage's has

- what is **seen**: models (type 2, index below 100, and 101), textures (type 3), scenes (type 5: lights, fog, cameras of
  the set);
- what the game **plays by**: collisions (type 1, index 2 and on), the module's data (20, 30, 10000), and the position
  models (type 2, index 100 and up): spawns, blast zones, camera, items.

Model 101 is where the Pokémon Trainer stands (`PokeTrainer00`), and everything in it is drawn. Many of Project+'s own
stages have more of their looks there, and some skins have all of theirs there. On a few stages it holds more positions
(its model is a `stagePosition...`), and stays the game's.
Pokémon Stadium 2 has those of its changes in 101 to 104, and its trainer is model 110 (`Place::trainer`). On other stages
110 is positions, or something the code never shows, so a skin's trainer there stays out.

### 1.1 Another build's stages, and proven code (`layouts.rs`, `proven.txt`)

All of this is read from the build's own card, under its own `pf`. What differs is the **code** that runs a stage: §2's
rules were found by playing Project+'s, and other code can look at what a skin changes. So a layout whose code isn't
**proven** takes a skin offline only: its own file, no larger than the largest file that the build itself has on that code.

- A module is known by the first 8 bytes of its SHA-256, or as `disc:<name>` where the card has none and the disc's runs.
  `proven.txt` has those that are proven, with the memory each takes for itself. Project+'s own were proven by §3.2.
- `examples/module_proofs.rs` makes what a module is proven with: up to three of its layouts' own files, and two made from each
  by §2's steps with a skin as unlike the stock stage as one can be, one with nothing to see and one whose animations take
  half as long. `harness/tools/stage_modules.py` plays them in Project+'s match. Proven: a fighter stands at the same place and
  the random numbers are the same in all three.
  (The random numbers go on from the stages played before in the same game, so the three are compared only after the same
  ones: `--most 1` plays each alone.) A code that differs on one layout is out for all the builds that have it.
- Not proven, by playing: vBrawl's Mario Bros., Norfair and Port Town, and in REX Port Town, Emerald Coast, and the codes of
  `PACMAZE_L_MARIOBROS` and `PACMAZE_START_QBERT`. Not possible to play: both builds' Castle Siege, vBrawl's Mushroomy Kingdom,
  Cobalt X's `NORFAIR_DEPTHS_Z_SV`.
- Brawl Minus 5.1.5: 31 codes of its own are proven. Out by playing: Port Town, Fawful's R stage, the R stages of Donkey
  Kong, Delfino, Mario Bros., New Pork City, Stadium 2, Norfair and Smashville, and the code that Yoshi's Story 64 shares
  with Fourside, Fountain of Dreams, Hyrule 64, Kongo Jungle, Metal Cavern, Mushroom Kingdom, Subcon, Saffron and Trophy.
  Not possible to play: both Castle Sieges, Dream Land and Green Greens, Yoshi's Story.
- A new version of a build with other code in a stage makes that stage offline only, until it is proven.
- Villagers (`Code::cast`) draw by lot what they do as an animation ends, so one with other animation times stays out.

## 2. What a stage skin is made into (`fit.rs`)

The skin's own file is never used online. The launcher makes one from two: **the stock file, with what is seen taken from
the skin**. Whatever a maker changed or broke in the rest makes no difference, and the game plays by the same bytes on
both machines.

That only looks right when the skin was made over the same ground. So a skin **fits** a layout when

- its collisions, with every bone at rest, lie within 2 units of the stock ones everywhere, floors compared with floors
  (`NEAR`; a fighter is about 20 units tall). Walls and undersides may be 4 away (`NO_FLOOR`): nobody stands on them;
- each moving platform hangs on the same bones, and the animations move those bones the same (the CHR0's own bytes);
- every model of its has a place that the stage's code shows;
- the result is within the room the layout has for it (`Place::room`);
- where the stage's code waits for animations, its own take as long (`Place::waits_for`, below).

It is held against all of the build's layouts, not only the one it is named for. Many old Project M stages fit a layout with
another name today, and a Smashville skin fits every Smashville.

**Repairs**, all of them in the file that is made:

| What the skin has | What is done |
| --- | --- |
| A platform that rests elsewhere (older versions of a layout) | Its bones get the stock rest place |
| A platform's model in another file than the stock one's | It moves to the stock one's index |
| Its animation has another name | The game asks for it by its number |
| Its key frames' pace is off in the last bit (tools round 1/length differently) | The stock one's |
| No model for a platform that goes about | The stock platform stays, and is drawn, with its textures |
| Its own platform on another model, that goes another way than the stock one | It is folded away with its rope and shadow, and what it draws goes on the stock platform (below) |
| Its own platform on another model, where both stand still | The stock platform stays, and draws nothing |
| Nothing for a stock model (a background) | The stock model stays, and draws nothing |
| An empty model where the stock one is empty too | The stock one stays (below) |
| Two lists of a model with one name | The right name (below) |
| A model at an index the stage's code never shows | It moves to one that is free (101 the last), or the skin doesn't fit |
| Animations the stage's code waits for go round, where the stock ones end | They end too |
| An empty model for a stock one, on a stage whose code never looks | The skin's stays (below) |
| Fewer scenes (lights, fog) than the stage's code asks for by number | The stock scenes stay (below) |
| Its own model where the stock stage's screen writes its text | It moves to one that is free, and the stock one stays, unseen |
| More than there is room for | Its largest textures are halved until it fits (below) |
| The stage's ARC isn't packed (the game has little room to load the file before it unpacks it) | It is packed |

**Platforms on another model.** Older versions of a layout had the platform on the stage's main model, with one animation.
Project+'s Green Hill Zones have it in a file of its own (80) with two, for hazards on (602 frames) and off (460, a
shorter way), and so have the Smashvilles (`_Half`). The file's own animation is all that moves a skin's: it was drawn on
the old way while fighters stood on the stock one (bug reports #1038 and #1041). So each platform of a skin's is held
against the stock one of its name, or that it lies over at rest (`Outline::is_over`), wherever it is. When either goes
anywhere, the skin's isn't seen: every bone that moves like it (`Models::along`; ropes, shadows and copies carry the same
key frames) gets no size and no animation (`Models::fold`), and the stock platform is. The skin doesn't fit where that
can't be: a platform over ground that stands still in the stock stage, or one that stands still on the bone all of its model
hangs on.

**The skin's platform on the stock one** (`platforms.rs`, bug report #1264). Most skins of Green Hill Zone and Smashville are of
that kind, and with the stock platform on them they looked half imported. So once the file is made, the stock platform's
model gets what the skin draws on its own: points, materials, shaders and lists of draws are copied behind the stock file, and
the model's lists point there. Its bones, its animations and how it is put together stay the stock file's bytes, and those are
all that the game plays by, hazards on or off.

- Each object goes on the stock bone of the name of its own, or of one it hangs on (`dai`, the rope's `furiko3`), or on the one
  that is where its own is. Places are those at the first frame of the animation: many makers leave a platform at rest
  anywhere. A bone of another size, or ground that lies elsewhere on it, is made up for in the points.
- Textures that the skin has in its model's own file come along as one more texture file, as the game doesn't look there for
  another file's model. The stock platform's are left out, so most of these files are smaller than they were.
- The stock platform stays where the skin's can't be taken over: what it draws isn't at the height of the floor or over half of
  it (a skin that folded only a rope), a part of it is turned against the stock bone, the model is of another version than the stock one's,
  or the file would be too large.
- Animations of its textures don't come along.

This is no part of the checks: a skin fits where it did. It is under `MADE_RULES` (`library.rs`).

**Smashville's underside, and Yoshi's Island's clouds** (bug report #1072). Project+ made the left underside of Smashville
like the right one, up to 3.2 units from where all older skins have it. By the floors' 2 units none of them fitted
Smashville, and they went to Big Blue's R layout, the only one with the old underside. And Project+'s Yoshi's Island has two
clouds that go about, which its R layout is without, on the same ground: every skin of that layout went to R. A platform that
goes about and that the skin has nothing for is drawn as the stock stage has it, so the skin needs no ground there
(`spare` in `compare`). Two heavy Smashvilles of six still don't fit there: with what the stage's own code needs, they are
more than the game has room for.

**The platform's name.** The game hangs a platform's ground on the first model of its name in all of the stage's files.
Older Smashvilles have `StgVillageFuyuuAshiba` as their main model, and there fighters stood on the skin's platform, on its
old way (x -110 instead of -76), only in the game of the player who had the skin: a desync. So a skin's model that has the
name and bone of stock ground in another file loses its name (`Models::unname`).

**The platform's textures.** All of a stock stage's textures beside the skin's are often more than there is room for, and a
platform without its own is black. Only those its model names are taken (`brres_edit::only`). Where even they don't fit, the
skin doesn't.

**The empty models matter.** Old Smashville skins played with other random numbers than the stock stage, which online is
a desync: their fifty empty models have a bone `Static` where Project+'s have `TopN`, and the stage's code looks for it.
With the stock ones left in place the numbers are the same.

The code that most stages run with (`st_final`, `st_battle`) never looks, and there the skin's own empty ones take their
place (`Place::blind`): the file is smaller, and nearer to the maker's. (One Skyworld skin froze the game at the start of
a match with the stock ones in it.)

**The villagers.** Smashville's code draws random numbers for each villager that has a body (models 31 to 67), and Green
Hill Zone's for each of those who run by (10 to 13). A skin's that isn't the stock one bone for bone stays out
(`Place::cast`).

It draws one too each time the plane, the balloon, the UFO or the taxi with its lights has gone by (models 6, 11, 12, 15 and
16), so a skin's that takes another time than the stock one stays out as well (`Place::passing`). Found by playing with one
model at a time made twice as fast: 6, 11, 15 and 16 changed the numbers, and the UFO's way is longer than those games were.

**The scenes.** Smashville with a file for each time of day takes one of its scenes (lights, fog) by the hour. A skin with one
scene for all hung the game before the match at 2:00 and 13:00, and ran at 18:00. So there a skin whose scenes aren't the
stock ones by name gets the stock ones (`Place::by_hour`). The code's layouts of one file (Big Blue's R, Smashville's R,
Onett's R) ran at all three hours with one scene, and keep the skin's. Try such a thing at several hours (Dolphin's
`Core.EnableCustomRTC` and `CustomRTCValue`).

**The seasons** (bug report #1110). Yoshi's Island has eight scenes in one file, one for each season and one for each change
between two. It starts in a season drawn by lot, and asks for its scene by number (`updateSeason` of the decompilation's
`st_crayon.cpp`). A WarioWare skin with one scene in that file closed the game at the start three times of four, and hung it
as the season changed otherwise: the stage's checks played 3,000 frames, and that came at 3,662. Other codes count their
scenes too (Halberd, Distant Planet, Shadow Moses, Pirate Ship), so on every code but the blind ones and Smashville's a skin
with fewer scenes in any of the stock stage's files gets the stock ones (`Place::by_number`). Play a stage as long as it
takes to go round: 5,000 frames on Yoshi's Island.

**Pokémon Stadium 2's changes** (bug report #1110). Project+'s stage still has the ground of ice, wind, rock and electricity,
29.6 units from anything a skin of it has. Its code (`st_stadium_static`) turns that ground off as the stage is made
(`setEnableCollisionStatus` on models 5, 7, 8, 9, 200 and 201) and never does anything more. So a skin needs none of it
(`Place::unused`). It went to Poké Floats' or Bell Tower's R layout before, which are without it. The stock models stay, as
the code finds the ground by them.

Nor does it ever show the signs of those changes (models 20 to 24). A skin's own models went there as if they were free, and Poké
Amie Stadium had no sky (bug report #1161). Now they are the last that are taken (`Place::hides`), and a
layout where all of the skin is seen comes before one where some isn't. Donut Plains has no other stage, and lacks a part of
its background there.

The skins with their sky in model 101 (Floats Stadium, Poké Amie, Club DTP, Black Mesa, Dr. Wily) still had none on Stadium 2
itself (bug report #1168): 101 is positions there, and only the signs were left. Its trainer's place, 110, is drawn like
101 is elsewhere, and is where the sky goes now.

**Models that stand by their root bone** (bug reports #1253 and #1255). Most of a stage's own code makes its model files as
`grMadein`, which have a place, a turn and a size of their own, and the game puts those in the root bone of the file's first model
(`grMadein::create`, `setCalcuCallbackRoot` with 7). Most models have nothing in that bone. The hall of Umamusume: Tracen
Anniversary is turned upright and moved back by it: in the place of Stadium 2's search light (model 4) it lay around the camera, and
all that was seen was blue. Galar Stadium, Black City, Piranha Heights and Bell Tower have such models too. The trainer's place
isn't made that way, and shows a model as it is, so the first file like this (`Models::askew`) goes there, before any other that
needs a place. There is one such place: with two of them, another layout comes first (`unseen`). The code most stages run with
(`Place::blind`) shows all files as they are, which is why the same skin was right on Stadium 2's Z layout.

**Ground on nothing.** Some stock ground hangs on a bone that no model of its stage has, and lies where it is written. A
skin with such a bone would take it along, a third of a unit down on Metal Cavern, so it isn't for that layout. Ground
marked as having points of its own (the object's flag 2) still goes along when an animation moves its bone, as Subspace's
steps do, and counts as a moving platform then.

**Two bones of one name** (bug report #1176). Some tools leave a copy of a bone in a model, with its name. The game finds a bone
by the search tree of the model's list, which leads to one of the two, not always the first (`found` in `model.rs`). P+FR
Stadium is Project+'s Stadium 2 with a second `NewSize` before the one that its ground hangs on and its animation holds. By
the first of the name its ground seemed to move another way, and it was offline only.

**Whispy.** Dream Land, and the three other stages with the tree, draw the random number for its next wind when the
tree's animation ends. Skins made over an older version have waiting animations that go round and never end, which again
is a desync. They get the stock ones' marks, and a skin whose tree takes another time, or has one animation of its face
for all its movements, isn't for that layout.

**The room.** The game's stage heap has 6.4 MB, but `.param` +0x24 is what a layout's code wants of it for itself: 2 MB on
Pokémon Stadium, 3.3 MB on Lylat Cruise, 4.7 MB on Castle Siege, 0 on most. A larger file is written over what comes next
in memory, and the game never gets into the match.

There is a second heap, of 524,544 bytes, that every stage's models are shown from (`StageInstance`). A small file can be
too much for it: a Green Hill Zone of 156 models never loads. What a skin takes of it was measured on 117 of them (sd
24 KB): 980 bytes a model, 250 a material, 230 more where the file's textures are swapped by an animation, 820 more where
they are moved by one, and 30 a bone where bones are (`Models::built`). The stage's own code takes from 10 to 150 KB, and
more on a few (`layouts.rs` `OWN_OTHER`, measured on every layout).

Stock models that nothing is seen of are only there for the stage's code. Their own textures are made one block large
(`brres_edit::small_textures`): Smashville's villagers have 1.4 MB of them, which kept most larger skins off Smashville. They
have to stay by name. Smashville's code looks for the villagers' eyes and mouths (`e.0`, `m.0`), and draws other random
numbers without them. That showed at 2:00 and not by day. The textures that a platform's animations swap in are read from them
(`swapped_in`), so of Yoshi's Island's 5 MB only the clouds'
1 MB come along. The 2 MB that Pokémon Stadium 2 wants for itself are real: a skin of 5.7 MB never got into the match there.

**Smaller textures** (bug report #1161). That leaves 4.6 MB on Pokémon Stadium 2, and many skins made for it have 5 or 6: Evo Stadium,
Pokemon Stadium 3 and KOF Stadium lie on its ground to the unit, and were refused as fitting nothing. Where the room is all that
a skin lacks, its largest texture is halved, then the largest again, until it fits (`smaller` in `fit.rs`; the pixels are
only made when the file is). A texture is halved twice at most and gets no side under 32, a palette's stays as it is, and so does
one that the stock stage has by the same name, as the stage's code may draw on it (the big screen). When that isn't enough the skin
is too large.

**The misnamed lists.** A model names the lists of commands it is drawn by: `NodeTree`, `NodeMix`, `DrawOpa`, `DrawXlu`.
Some tool wrote `DrawOpa` on the `NodeMix` too, and the game hangs while it loads the stage (Metal Cavern, GameBanana
148994). A list's first command says which it is, so the name is put right, for a game alone as well. One that can't be is
unusable.

### 2.1 What is only scenery (`scenery.rs`)

Potato Mode draws a stage without its background (`docs/game-code.md`, Potato mode). The plugin knows the game's own stages by
their models' names, which say nothing on a skin: backgrounds stayed, and a skin with its ground under a listed name lost it
(bug report #1058). So every file for the card, an offline one too, gets marks that the plugin goes by.

- An object is scenery when none of its triangles is within 100 units of the ground (five fighters), or of the places 80 and
  160 below it, where a stage has its rock and its pillars. Bones are at rest for this.
- A model of scenery alone is marked as that. One with both has the mark on each object, as many skins have all they show in
  one model.
- What can't be read is the stage's. So is everything, when less than half of the ground would have anything left at it: some
  animation puts the stage where it is seen.
- The marks change nothing in a game without Potato Mode, and are no part of the checks. `MADE_RULES` (`library.rs`) is
  bumped when they change, and the files are made again.

## 3. Verdicts (`check.rs`)

- **Online**: it fits at least one layout. It can be on any of those.
- **Offline only**: it plays another way than every layout, and its file name says which stage it replaces. Its own file
  goes on the card, as its maker made it, when the player plays alone. Play leaves it off.
- **Unusable**: it plays another way, and no stage of the build goes by its name, it is too large, or the
  game would hang on it. Two stages' code hangs without some of its own models or data (`layouts.rs` `CODES`): Fountain of
  Dreams, which old files lack its two platforms and mirrors for, and Dream Land.
- A file with no ground or nothing to see is no stage at all (stage select pictures, a module's data), nor is a results
  screen (`STGRESULT...`). Every `.pac` of a mod is looked at: many makers name theirs by what it shows ("GRIMA.pac").
- Castle Siege has a second file for its halls (`STGCASTLESIEGE_SBG.pac`), which no layout names. Skins of it are unusable.

Names are read loosely (`named_layout`): Brawl's and Project M's own (`STGDXSHRINE`), and "STGBATTLEFIELD (Wifi Safe).pac".
A mod's code (`.rel`) and `.param` are never used.

`CHECK_RULES` is bumped when a verdict can change. The player's stages are checked again when it, or the card's stages, change.

### 3.1 The list of checked mods

As with the skins (`skins-library.md` §4.2): `check_mods` has a second kind, `stages`, whose list is
`website/skins/checked-stages.json`. The server brings it up to date every day.

    cargo run --release -p ppo-check-mods -- --kind stages --lists ../../website/skins --card <P+ sd.raw> --disc <extracted disc>

The first list (2026-12-23) has 903 mods: 304 with every stage online, 58 with some, 296 offline only and 245 unusable.
Most of the unusable ones are whole new stages, with a slot and code of their own. Three weren't checked: a file that is
gone, and two that aren't the file GameBanana says.

### 3.2 Tried in the game

Each sample was played in the game for 50 seconds by one fighter who stands still, next to the stock stage: at the end the
fighter had to be at the same place, and the game's random numbers the same.

- **Online**: 319 files, on 108 layouts, all the same as stock. Every rule of §2 past the first three is from one that
  wasn't.
- **Offline only**: 120 files over 34 stages' codes. 119 load; one on Flat Zone stops at the start.

A standing fighter only feels the ground under it. That the platforms move the same is from the files, not from this:
that a skin's was drawn somewhere else went unseen here. To look at one, play the made file and the stock one with hazards
off, as online play has them (`gmGlobalModeMelee+0x29` bit 0x20), and compare pictures of the same moments.

## 4. The player's stages (`library.rs`)

`<userData>/stages/`: `library.json` (the stages, and for each build their verdicts and which layout shows which), `files/<sha256>.pac` (as they came),
`made/` (the files for the card, by rules, skin and card; what no layout needs is deleted when the launcher starts), `looked/`
(mods opened in the list, 256 MB of them).

- One layout shows one stage. A stage can be on several layouts.
- A newly installed stage is on at once, on the first layout of its stage that shows none of the player's. One whose name
  says no stage goes to a plain layout before one behind a button. Of files for the times of day (`STGVILLAGE_01.pac`), the
  first has all of Smashville and each other one its time.
- When the checks change, a skin that is still on the layout the launcher had picked for it moves to the one it would pick now,
  if the skin didn't fit there before and nothing is on it (`bring_home`). What the player picked stays.
- Play puts the online ones on the card, a game alone all of them (`For`). Snapshots of a game's start have the online
  ones, like Play.
- The files replace the card's own (`allocate_file` in the overlay), so stages need no room on the card.

Which stages are on, and their pictures, belong to a profile ([skin-profiles.md](skin-profiles.md)).

## 5. The page (`pages/stages`)

Made like the Music tab: **Stages** (the stage select's stages; one opens on its layouts, and a list of what each can
show, Project+'s own first), **Downloaded**, and **Install**. The game is picked at the top, as on the skins' tab.

- Install is the skins' own list (`listing_browser.tsx`): the same sorts, Verified, Added, Featured, Hide installed, Hide
  mature and search, over GameBanana's Brawl stage categories (`listing.rs` `STAGES`; result screens, Subspace and the
  Wi-Fi waiting room are left out).
- A mod's page shows each stage in it: where it goes, whether it plays online, and a live preview before it is installed.
- **Stage select icon**: a small icon in the corner of each stage's card, and on its page, opens the choice of §6.
- **Live preview**: the skins' preview match, started on that stage. The layout's `.param` stands in for the one its slot
  picks without buttons, so no buttons are needed. Another build's stage is shown in Project+'s match too, with its code.
- The page's one import takes stage files too, from any tab. On the Stages tab they come first.

## 6. The stage select's pictures (`art.rs`)

Each stage of the player's, and each of the game's own layouts, has a choice of picture: the game's own, the one its mod
came with, one drawn of the stage, or one the player uploads. One choice is for both of the stage select's pictures, the
square icon and the wide banner. All start with the game's own, a stage of the player's too: players know the stages by
them when they pick and ban (bug report #1247). Another shows only once the player picks it. The choices are in
`library.json`, the pictures in `stages/art/`.

- **From the mod**: small PNGs in it with the size of an icon (128x112, 64x56) or a banner (312x112, 176x176), the
  nearest in folders and name to the stage. In a mod of several stages only one that is clearly that stage's. Mods
  installed before this kept their `.pac` alone, so theirs are there after a new install.
- **Drawn**: `costume_render::draw_stage`, from the stage's file with its own lights and fog (SCN0), seen from where the
  fight is. Where the backdrop ends inside the picture, it is drawn from further away through a narrower field, which
  leaves the ground as large. Models are posed as at the first frame of their own animations: at rest, what flies by now
  and then stands in the middle of the stage (`motion.rs`). What hides the fighters' place is left out, whole objects at
  a time: walls and props before them, figures among them; of a house they stand on, the front is cut away
  (`clear.rs`). When that leaves little to see, all of it stays. A stage that is itself dark before a bright sky is
  lifted. Drawn once, then kept (`DRAWN` goes up when it changes). A few stages can't be drawn
  (Castle Siege's), and have no such choice.
- **On the card**: Play paints the textures `MenSelmapIcon.NN` and `MenSelmapPrevbase.NN` in the build's
  `sc_selmap.pac`, in the overlay with the stages (`card_list.rs` `paint_stage_select`), on top of the skins' stock icons.
  The textures keep their sizes, so the file is as large in memory as before.
- **Frames**: what nearly all of a build's icons share (the frame, a banner's dark lines) stays. It is found in the
  build's own file; the launcher ships none of the game's pictures.
- **Layouts behind a button**: on Project+ the banner has a strip for each of L, R and Z, and a skin there changes its
  strip alone, with the button's picture left on it. The icon is always the plain layout's. Banners laid out in another
  way (some of Cobalt's) are left as they are, and so are other times of day, which have no picture.

## 7. Tests

- `crates/stages`: small stages made in the tests (`made_up.rs`), one test a rule and a repair, and a card with three
  layouts for the library. Broken files: every seventh byte cut or flipped.
- `examples/check_files.rs`: the checks and the made files for a list of real ones.
- `examples/stage_pictures.rs`: the pictures (§6) drawn of a list of real ones, or of all of a card's.
- `pages/stages/stages_page.test.tsx`; stories in `skins_page.stories.tsx`.
- `harness/tests/test_stages.py`: two copies of the game. One plays a set online with a Smashville skin on, against one
  without: every frame's state is the same on both, and only the owner's screen shows the skin. The other loads a stage
  with other ground in a game alone.
  `test_only_the_owner_has_them_on_a_mod` is the online one for another build (vBrawl by default).
- `harness/tools/stage_modules.py` plays what `module_proofs.rs` made and prints the lines for `proven.txt` (§1.1). A play that
  fails while the computer is busy (no picture in time, a game that stands still) proves nothing: play it again with `--again`.
