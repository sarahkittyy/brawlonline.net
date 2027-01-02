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
| `hang.rs` | Moves each joint's share of the mesh to the bone of its name, turned along the limb and stretched to its length. |
| `material.rs` | Melee's layers of textures, light and see-through parts as Brawl's shaders; and each one's steel copy for the Metal Box. |
| `model.rs` | Writes the model file around Project+'s bones. |
| `find.rs` | Finds the costumes in an archive by what is in them, pairs Popo with Nana, and names the variants. |

`VERSION` in `mod.rs` is counted up when the same file converts to another costume than before.

What the real skins needed beyond the plain case:

- Parts Melee hides by a table: the far-away copy, the metal copy, Samus's ball, Yoshi's egg, Peach's racket and pan. Those that
  Brawl shows at times hang from the bone that shows them there.
- Swords, shields and hammers hang from Project+'s own weapon bone, which its animations move, not from the hand.
- Mr. Game & Watch: a flat figure over a larger line, drawn by order and without depth; his props are matched to Brawl's.
- Fox's and Falco's blasters and Ness's bat are files of their own in Melee: Project+'s stay.
- Jigglypuff's hat is a second skeleton beside her: the game puts it on joint 6, whatever place the file gives it.
- A part that is wholly see-through is one the author hid: it is left out.
- A costume with more textures than the game has memory for gets smaller ones (512, 256, then 128).

The pictures (portrait, battle portrait, stock icon) are drawn from the new costume (skins-library.md §5.1). The ones a Melee
skin ships with are of another size and another pose, and aren't used. For these, the body is told from the other models
in the file by name (`Shd`: a shadow; `Wpn`: a weapon): a very plain body has fewer triangles than its own shadow.

## What isn't taken over

- Blinking, hurt and other faces: a converted skin keeps one face.
- Parts that change their shape (few have any).
- Effects and projectiles of the skin's own, such as Mr. Game & Watch's other props in `PlGw.dat`: in Melee they are in the
  fighter's file and not the costume's. Changing that file changes the fighter for every player.
- Cloth and tails follow the part they hang from; they don't swing by themselves.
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

Not tried yet: the steel look of the Metal Box, a real Wii, and EmissaryRecomp.
