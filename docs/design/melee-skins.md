# Melee skins on Project+

SSBM Nucleus (ssbmnucleus.net) has about 3,400 posts of Melee costumes. The launcher lists them in Install beside
GameBanana's, imports their links, and turns a Melee costume into a Project+ one while it goes into the library. A `.dat`
from a file, a folder or any other link is taken the same way.

## Why it can be done

A costume holds no animations in either game: only a skeleton, a mesh that hangs on it, and textures. So nothing has to be
animated again.

- Brawl's fighters were made from Melee's: the bones of the same part of the body have the same names. Melee's own table
  (in `Pl<Fighter>.dat`) says which joint is which part.
- Both consoles' graphics chips read the same texture formats, so textures are copied as they are.
- **Safe online**: the new costume is Project+'s own file of that fighter with another mesh, other materials and other
  textures. Its skeleton isn't touched, byte for byte, and the skeleton is what a match depends on. The usual checks
  (skins-library.md §4) run on the result like on any other skin.

## The conversion (`crates/skins/src/melee/`)

| File | What it does |
| --- | --- |
| `dat.rs` | Reads the `.dat`: joints, objects, materials, points. The file is a stranger's: every read is bounded. |
| `fighters.rs`, `tables.txt` | Per fighter: each joint's part, and which objects are hidden or shown at times. Numbers alone, made by a script of the game's own files. |
| `hang.rs` | Moves each joint's share of the mesh to the bone of its name, turned along the limb and stretched to its length. See below. |
| `material.rs` | Melee's layers of textures, light and see-through parts as Brawl's shaders; and each one's steel copy for the Metal Box. |
| `props.rs` | What a fighter holds or throws, from the fighter's own file (`PlGw.dat`) a skin may bring. |
| `model.rs` | Writes the model file around Project+'s bones. |
| `find.rs` | Finds the costumes in an archive by what is in them, pairs Popo with Nana, and names the variants. |

### Made again when the converter gets better (`library/remade.rs`)

A skin is converted once, when it is brought in, so a mistake of the converter would stay with everyone who had it by then.

- The library keeps what each Melee skin was made from beside it: `<sha256>.melee`, compressed (the costume's file, Nana's, the
  fighter's own). Nothing is downloaded again, and a player's own `.dat` may be gone.
- The skin's entry says what made it (`madeBy`). That is a number of the converter's and the picture drawer's source, worked out by
  `build.rs`: any change of that code makes the skins due, and there is no version to count up. Where nothing comes out otherwise, the
  skin stays the same file.
- Some seconds after the launcher's start, and not while a game is open, those of another converter are made again. Each takes its own
  place: name, switch, place in the game and the pictures the player gave it (`given`) stay. The pictures drawn of it are drawn again.
- It is made on the costume of Project+'s it stands for already, which the others see. That may be one of the Brawl disc's.
- One that would come out worse (not usable, or no longer safe online) or can't be made stays as it is, and is tried again at the
  next start.
- The entry remembers what it was called before (`was`): a profile finds it by that. Those files go at the next start, as a game
  may have just started with them.

What the real skins needed beyond the plain case:

- Parts Melee hides by a table: the far-away copy, the metal copy, Samus's ball, Yoshi's egg, Peach's racket and pan. Those that
  Brawl shows at times hang from the bone that shows them there.
- Swords, shields and hammers hang from Project+'s own weapon bone, which its animations move, not from the hand.
- Mr. Game & Watch: a flat figure over a larger line, which is drawn first and without depth. The figure's own pieces hide each
  other by depth, flat as he is (a mouth wraps around a rounded body, and its far half must not show). Those the author marked
  (bit 27 of a material's flags, such as eyes) go over whatever is there. The pictures' drawer (`costume_render`) does so too.
- Jigglypuff's hat is a second skeleton beside her: the game puts it on joint 6, whatever place the file gives it.
- A part whose points follow several joints keeps them as they stood with the whole body, in all of Melee's own. That holds for
  parts of the top joint alone: tools also hang a crown or a cape from a joint in the body, and its points are as seen from
  that one (`mixed_from` in `dat.rs`, as the game has it).
- A part that is wholly see-through is one the author hid: it is left out.
- A costume with more textures than the game has memory for gets smaller ones (512, 256, then 128).

### Where the two skeletons differ

Bones of one name mostly stand in the same place of the body, but not all. A mesh moved to them blindly has gaps, most of all one
made of hard pieces:

- **Feet**: some of Brawl's ankles are higher up the leg (Mario, Luigi, the Ice Climbers). Feet and toes keep their height over
  the ground.
- **Pivots** (`XRotN`, `YRotN`) are lower in Brawl for some. They keep their place on the hips, and move with them.
- **The spine**: Brawl has a chest or a waist bone that Melee lacks for many. What is above that bone follows it, or the chest
  stays behind when the shoulders lean. A bone of the trunk that is far from where the body says keeps its place in the body.
- **Hands** are turned along their fingers: Ganondorf's arms stand about 40 degrees another way.
- **Tails, capes, skirts, hair, ears** have no part in Melee's table. `swing` lines in `tables.txt` name their joints and the bones
  of Brawl's that move them. One that lies as Brawl's does keeps its shape; another is laid along Brawl's bones, as its
  animations start from there. Young Link's cap is left out: Toon Link's stands straight back.

### What a fighter holds or throws

Melee has it in the fighter's own file (`Pl<Fighter>.dat`), and many skins bring that one along. Project+ has Mr. Game &
Watch's things, Fox's and Falco's blasters and Ness's bat in the *costume's* file, as models of their own beside the body
(`WpnGameWatchRescue`, `WpnFoxBlaster`). So a skin has its own there too, and it is as safe online as the body: these are looks,
and what a thing hits and how it flies is in files no costume has.

- `tables.txt` says for each thing which of Project+'s models it is, and where each joint's piece goes on that model's
  bones. Brawl's shapes are Melee's piece for piece, so most go as they are. Project+'s bones stay and only the mesh is new.
- It also has a print of Melee's own shape. A thing with that shape and without pictures isn't the author's: Project+'s stays.
- Which joints are Mr. Game & Watch's figure and which the line is a list in his file, not in the material.
- His colours are in his file as well, one for each costume and one for the line, whose alpha is how much of it there is over the
  figure's. The body, the things the skin brings and the ones it doesn't all get them: Project+ colours its own by an animation
  (`AnmClr`) with a picture for each costume, and every picture gets the skin's colour.
- Food: Project+ has three kinds Melee doesn't. A skin's own food takes their place, or its bananas would come with steaks
  among them. What only Brawl has (his fish tank, the octopus) stays and gets the colours.
- Textures: a thing finds only those of its own group (byte 8 of its entry's header), so they go in a texture entry of that
  group. Fox's blaster is the exception: it uses the body's.
- A fighter's file goes with the costume in its folder, or is the only one of that fighter. One without a costume is a skin too:
  Project+'s own costume in its colours (many of Mr. Game & Watch's are that alone), or with its blaster.
- With a blaster of its own, a skin has none in the holster, as in Melee.
- He is flat and turns around by being mirrored, so his plain pieces are drawn from both sides: some skins have them one-sided,
  and lost their colour facing one way. A piece with a picture keeps the author's side.

A pack with one costume for each fighter, each in its own folder or archive, has the skins named by those ("Falco - The Sky
King"): the files all say "Neutral". After an import of several fighters' skins Downloaded lists those alone, by a search for the
mod's name, as they'd be far apart otherwise.

The pictures (portrait, battle portrait, stock icon) are drawn from the new costume (skins-library.md §5.1). The ones a Melee
skin ships with are of another size and another pose, and aren't used. For these, the body is told from the other models
in the file by name (`Shd`: a shadow; `Wpn`: a weapon): a very plain body has fewer triangles than its own shadow.

## What isn't taken over

- Blinking, hurt and other faces: a converted skin keeps one face.
- Parts that change their shape (few have any).
- Things Project+ has in a file of the fighter's and not of the costume's: Dr. Mario's pills, Peach's turnips, Yoshi's eggs as
  he throws them, Sheik's needles. Such a file is the same for every player of that fighter.
- Effects, sounds and moves.
- A body made as one stiff block over the head and the chest (SpongeBob on Popo) bends where the neck is: head and chest turn apart
  in Project+'s animations.
- Pichu: Project+ has none.
- One with more triangles than fit in a costume (1 of 348 tried) is refused, with the reason in the log.

## The site (`nucleus.rs`, `sites.rs`)

- Its public API: `https://ssbmnucleus.net/api/public/v1/mods?type=costume`, by fighter, word and order; `/mods/<id>` and
  `/mods/<id>/download?view=1`, which is always a zip. An install asks for the same address without `view`, which is what
  counts as a download for its maker; only looking at a skin doesn't.
- A mod's id in the launcher is `nu<number>`. An installed skin remembers the link of its page, which older launchers can read.
- The list is GameBanana's and Nucleus's merged (`Sites`): by number of downloads, likes or views they take turns, since the two
  sites' numbers don't compare; by date or name they are in one order. Only the sites that are on are asked.
- The maker is credited, and who posted it where that is another name.
- Its date of an update is changed for most posts at once, so Recently updated goes by when a mod was added.

## Tried on

348 costumes of 26 characters (2027-01-02): 347 convert and pass the online check, about a tenth of a second each. Their
pictures were compared with the site's own. In the game: photos of every kind of move in an offline match with Samus, Fox,
Mr. Game & Watch, Jigglypuff, Kirby, Bowser, Marth, the Ice Climbers, Link, Peach and Yoshi, and an online match as Captain
Falcon without a desync.

The 50 skins of the site that bring a fighter's file make 126 costumes, all of which pass the online check. In the game: ten
moves of Mr. Game & Watch with five of them, facing both ways, and the pistol, Uzi and sword of a Fox, a Falco and a Ness.

With the differences of the skeletons taken into account, 266 costumes were made again (265 pass, the large one is refused) and
Melee's own plain costumes were drawn next to Project+'s: the same poses, tails and capes included. In the game: a low-polygon Luigi,
SpongeBob and Patrick, a banana of Mr. Game & Watch's, Mewtwo, Marth, Zelda, Ganondorf, Fox and Peach standing, moving and
attacking, and an online match as Mewtwo without a desync.

Kings of Melee (post 17732, 8 fighters) has its crowns, capes and furs on joints in the body: all 8 pass the online check, and
Marth, Falco and Fox of them were photographed moving in the game.

Not tried yet: the steel look of the Metal Box, a real Wii, and EmissaryRecomp.
