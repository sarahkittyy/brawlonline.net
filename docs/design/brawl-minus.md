# Brawl Minus as a game of its own

Brawl Minus 5.1.5 (official v5.1.5-1, 2026-11-07) with queues, Ranked, rooms and Direct, on the same
plugin as P+. It is the first mod that has no Syringe, and the first with Project M's stage select.
The general list for a new mod is `adding-a-mod.md`; this page is what is particular to Minus.

## 1. What it is built on

Its codeset is built from P+'s sources (File Patch Code, BrawlEx's 0x80 character slots, P+'s Special
Versus), so its character select meets the plugin's contract. What it does not have:

| Missing | What we do |
|---|---|
| Syringe | The launcher adds it to our copy of the card (section 2) |
| P+'s stage select files (`.rss`) | The plugin knows Project M's design: pages in the codeset, one strike bit per slot (`build.cpp`, `variant/old_stage_select.cpp`) |
| P+'s stage switch page | Brawl's own random stage page is used, with its own tile order and texts (`stage_switch.cpp`) |
| `NETPLAY.GCT`, Code Menu | One codeset for offline and online; nothing to turn off. The launcher gives EmissaryRecomp `RSBE01.GCT` for online play (`emissary/src/launch.rs`) |
| Hazard switch | `layout.hazards: [1]`: stages play their hazards, but Pokémon Stadium 2 in Ranked and 2v2 (below) |
| Auto L-cancel | Not offered (`game_special`) |

## 2. The card: Syringe added by the launcher

`crates/dolphin_mods/src/syringe_boot.rs` writes P+'s Syringe boot code into a card whose codeset has
P+'s File Patch Code and no Syringe, and puts `sy_core.rel` beside it. It looks at what the card has,
not at the mod's name. The boot codes change, so the card has two keys, and both are in mm's table:

| Card | Key |
|---|---|
| As its makers publish it | `79c664131758faa3c12f093162b6d4dd` |
| With Syringe | `7ab01604e9d79eb27c493c62e67e19da` |

## 3. Stages

The table has the 60 stages the stage select offers. `0x5D` (Princess Peach's Castle) has a place there
but no `5D.asl` on the card, so it is not playable online. `0x43` is King of the Hill.

Ranked follows the mod's 5.1.5 tournament ruleset (since 2026-12-25; before, the official one for 4.2, 2018):

- Starters: Battlefield, Final Destination, Smashville, Spear Pillar, Minus Arena.
- Counterpicks: Lylat Cruise, WarioWare, Yoshi's Story.
- The winner bans **three** (`bans` in Ranked's ruleset), everyone else's Ranked two.
- 4 stocks, 8 minutes, best of three, no items; a ledge grab limit of 40 at a time-out (every mode).
- Lucario's 999% taunt is off (section 4).

2v2, Unranked and Direct play thirteen: Battlefield, Final Destination, Rumble Falls, Yoshi's Island (`0x0D`),
Lylat Cruise, Fountain of Dreams, Spear Pillar, Minus Arena, Smashville, PictoChat, Yoshi's Story, Green Hill
Zone, Dream Land 64.

Not as that ruleset: an exact tie (the last stocks lost on one frame, or a time-out with the same stocks and
damage) plays Brawl's sudden death, where the ruleset plays another game of one stock and three minutes.

**The bans and the taunt need release 0.2.76 on every player's side**: each game works both out itself, so mm sends
`bans` and `noMaxAura` in `get-ticket-resp` only when every player's build knows them (`rules.rs`
`RANKED_BANS_RELEASE`, `NO_MAX_AURA_RELEASE`); with an older one in the game it is two bans and the taunt as the mod has
it, for everyone. The lists and the ledge grab limit need no release.

A set's stage select (Ranked's, a room's) shows only the set's stages, on one page, as Project+'s does
(bug report #1049: Pokémon Stadium 2 is on the mod's page 2). Minus's page table is in its codeset, which
writes each page's count again every frame, so the plugin changes that line as well and puts both back
after the stage select (`old_stage_select.cpp` `writeProjectMPage`). Minus's own layout for nine icons is
rows of three, four and two.

**Pokémon Stadium 2 without its transformations** (bug report #1049, 2026-12-25). It was in the lists until later that
day and is in none now, so no entry asks for this; the code stays for the replays of those games, and for a list
that has the stage again. In Direct, rooms and offline it transforms. Minus has no hazard switch and its `Pokemon_Stadium_2.param` loads the disc's
`st_stadium.rel`, which never reads one. (`st_stadium_static.rel` on the card is Minus Arena's.)

- The rule: a queue's `rules` in `games.json` with `hazardStages: [20]`. On a build with no hazard switch mm
  keeps only the stages the plugin can stop (`MatchRules::frozen_stages`), only for the queues (a room's rules still
  lose them) and only when every player's release is 0.2.75 or later: with an older build in the game the stage
  transforms for everyone, as it would change on one machine only.
- The plugin (`online_match.cpp` `freezeStadium`): every match frame it stops the stage's wait for its next
  transformation (`stStadium`'s `grTenganEvent` at +0x1DC). The rule is in the replay, so a replay and a watched game
  do the same.
- Test: `harness/tests/test_minus_stadium.py` (Ranked never changes, Direct does).

Every stage has an alternate on R (`<stage>_R`, a few on Y): online the picker holds R as offline, and
both games load it. The turn line sits over the player cards, left of the icons, where no page's
layout has any (`layout.sssLine`, `sssCards`); between the mod's two grids, the set page's icons covered it.

## 4. Characters

BrawlEx fighters: Pichu `0x3F`, Roy `0x40`, Mewtwo `0x41`, Waluigi `0x42`, Dr. Mario `0x44`, Ridley `0x50`.
Holding shield as the match starts plays another form: Bowser is Giga Bowser (kind `0x2C`), Wario is
Wario-Man (`0x2D`), Ice Climbers are Sopo (`0x3D`). The first two are banned online on every build; Sopo
is allowed, as P+'s is.

**Lucario's MAX aura** is off in every online match, rooms too, and stays offline. In `FitLucario.pac` the up taunt
(subactions `0x1BC`, `0x1BD`) sets `LA-Bit[147]` when the button is held, and its first event changes to action `0x115`
(down special) while that bit is set; `0x115` with the bit plays subaction 4 in place of the special, 30 hits of 34%
on himself. The entry's `noMaxAura` reaches the match as SESSION's `Special.noMaxAura` (+0x2EA, also in the replay);
with it `final_smash.cpp` (`stopMaxAura`) refuses that request from the taunt and clears the bit, so the taunt plays to
its end and the next down special is the plain one. Test: `harness/tests/test_minus_ruleset.py`.

## 5. Codes that had to change online

- **The waiting room's HUD file.** Brawl passes its "background" flag as the read offset for five HUD
  files. A disc read ignores it; the File Patch Code reads a card file from byte 1. Minus has
  `info_wifi_practice.brres` on its card, so the waiting room crashed. `training_room.cpp`
  (`readHudFilesWhole`) reads them from the start, on every build.

- **Ranked's player cards on the stage select.** They are cut out of `sc_selcharacter.pac`, and Minus's
  unpacks to 10 KB more than the largest free block there. `sss_portraits.cpp` then unpacks only its first
  4.5 MB, which has the cards.

- **Other players' room cards.** The mod's name tag codes (`0x8069B860` to `0x8069B87C`), which Brawl
  runs when it prints a card's plate, leave their own values in `r15` and `r17` to `r19`. The plugin kept
  "is sitting out" and the box's colour there, so Mario, Luigi and Dr. Mario had a CPU's grey card and a
  state box could keep the old team's colour. Every call into that module now restores them
  (`SEL_CHAR_FN`, `room_css.cpp`).

- **The number behind a portrait** (`area+0xB4`) stayed the panel's own: a joiner at P4 read P1 on their
  card. It now follows the slot, on every build.

- **The input buffer.** Minus plays each player's handicap as their input buffer (the code at
  `0x8085B784`: `gmSelCharData`'s record +0x26 / 10 frames; its box on the character select says "Buffer").
  Offline starts everyone at 100, 10 frames. Our records had 0, no buffer at all; on a build with that code
  (`Build::handicapIsBuffer`) they now have 100. **Everyone plays 10 online**: a player's own Buffer from
  offline is not carried over yet. Stock control, which keeps its counts in the handicap, stays off.

- **The name plate** is Brawl's own, the pencil at its right end (`layout.cardPlates`): with P+'s numbers an A
  on the pencil sat the player out.
- **Rank badges.** On Ranked's stage select they sit over that pencil, as on Cobalt (`sss_portraits.cpp`
  `badgeAt`). On the character select the rating's plate is dark with white numbers, as Minus's bar is, and
  the room bar's accent is the READY TO FIGHT band's purple (`room_bar.cpp` `LOOKS`, `PLATE_INK`).

- **Buffered Dashes read two bytes of leftovers** (2026-12-25; seven of the mod's first nine desyncs). When a
  fighter goes into a walk (status 1) or a slow turn (6) and the stick was flicked in the last 10 frames, the
  code at `0x807812DC` makes that a dash (3) or a dash turn (7), but only for transitions checked without a kind
  filter. `r25` points at that filter, a halfword on the caller's stack (Brawl reads it with `lha`,
  `0x807B5D80`); the code reads it with `lwz`, with the two bytes after it, which nothing sets. They are
  usually 0 and otherwise what earlier calls and interrupts left there, so one PC dashed and the other walked:
  the position, the damage and the random numbers are equal at the desync and one fighter's status is 1
  against 3, or 6 against 7. `Build::repairBufferedDashes` (every tick, both engines) makes it `lha`. A
  replay recorded before plays the dash wherever leftovers had stopped it. Test: `test_minus_buffered_dashes.py`.

- **Dr. Mario's pill reads a variable it does not have** (the other two). Its bounce script plays an effect
  if `LA-Basic[29] < 7`; the pill has 7 int variables and `getIntWork` (`0x8079920C`) checks no bounds, so it reads
  a word of the pill's memory that nothing writes: `0xCCCCCCCC` on a fresh boot (the effect plays, 6 random
  numbers), leftovers of an earlier match on a PC that has played one. The session now fills the free memory of
  the match's heaps when the stage is constructed (`docs/gameplay-rollback-status.md`, "The match's memory
  starts the same"), for every game. Link's, Toon Link's and other articles have such reads too.

Looked at and left alone:

- **Spear Pillar's buttons.** Three Gecko lines pick the stage's version from controller 1's buttons at
  `0x804F9FC2`, which would differ between the two players. Brawl never writes that address (checked
  with A+Y held, on the menus and through a load), so the lines never run.

## 6. EmissaryRecomp

The recomp found the plugin but its online core never ran: the core hangs on addresses inside the main
loop's function (`0x80016F8C`), which the recomp only stops at when it interprets that function.
Project+'s codes patch the function, so it was interpreted there; Minus's do not. The recomp now always
interprets it for the core (`brawl_online_core.cpp`, `Start`). **Minus needs a recomp release with this.**

## 7. The player's own skins, stages and music

Tried 2026-12-25 in Dolphin, each online with one player who has it: only the owner sees or hears it, 0 mismatched frames.

- **Music**: everything the tab does, on Minus's 81 lists. The card has 774 MB free, so there is room.
- **Skins** take the place of one of Minus's costumes, as in every mod. Of 41 Project+ costumes tried, one a fighter, 33
  can be on online. Offline only: Lucario, Samus, Pikachu, Ivysaur, Game & Watch, Wario-Man and Roy, whose skeletons are
  Minus's own. Roy and Mewtwo have no switch (`missing_from`), though Mewtwo's skeleton is Project+'s. R.O.B.'s was too large.
- **Stage skins** are the weak one. Those made for Project+ mostly don't fit: Minus's Battlefield, Final Destination,
  Stadium 2, Smashville, Fountain of Dreams, WarioWare and Spear Pillar have other ground. Dream Land and Yoshi's Story
  do fit, and their code isn't proven (`stages.md` §1.1), so those are offline only.
- Install's Verified mark is about Project+, whichever game is picked.

## 8. Not done

- Nobody has played it by hand online yet: everything below is the harness's.
- The recomp fix is in its repository but not in a release.
- `0x5D` (Princess Peach's Castle) is refused by the table; its place on the stage select stays visible.

## 9. What was tested

On the launcher's own copy of the card (Syringe added), 2026-12-24:

| What | Result |
|---|---|
| Every character of the roster against Fox, one minute, every frame rolled back | in sync |
| Every stage of the lists, the same way | in sync |
| Unranked, waiting room, a set of 2 | 0 mismatched frames |
| Ranked, a set of 3 with strikes and bans | 0 mismatched frames, rated |
| Direct, a set of 3 with R alternates | 0 mismatched frames, the alternates loaded on both |
| A room's best of 3, 2v2 sets, three players in teams, random teams, sitting out, the host's rules | played to their ends, in sync |
| The input buffer in a match, on a clean line and a bad one | 10 frames for both players, in sync |
| Unranked, recomp against Dolphin and recomp against recomp (with section 6) | 0 mismatched frames |
| P+'s online tests | what fails is P+'s own data: Code Menu, slot colours, tag costumes, secret stage lists, stock control, scripted players that say they play P+ |

A one minute game that ends level goes to sudden death, which `gprb_sweep.py` reports as `HANG frames
3818`. Its report has `desyncs_detected`: 0 is in sync. In that sweep the three Pokémon are kinds `0x1E`,
`0x20` and `0x22` (what `0x800AF80C` gives for their slots); the first byte of the slot table is
Pokémon Trainer's, whose modules do not fit.
