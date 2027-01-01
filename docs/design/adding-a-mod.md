# Adding a mod to Play: the checklist, and what went wrong before

For making a Brawl mod a game of its own (queues, Ranked, rooms, replays, a chip on Home), as
Cobalt, Project+ Ex, REX, R+, vBrawl and Combo Mode are. How the pieces work is in
`pplus-mods.md`; this page is the list to go through, and the bugs players found when a line of it
was missed.

- A new **release** of a mod we already have is much less: `mod-releases.md` sections 5 and 11.
- A mod in **Other Games** (whole-machine rollback, rooms only) needs none of this:
  `play-anything.md`.

Legend: **[bug]** = a player or a test met it, with the commit or bug number that fixed it.

## 0. Before any work: can it work?

- [ ] **Get the newest official release from its makers**, and note its version, link and hash.
      Community repacks exist; compare the codeset's hash with the official one before trusting it.
- [ ] **What is it built on?** Look at the card's top folder and the codeset's source.
  - P+ v3.2's framework (Syringe, File Patch Code, P+'s stage select): meets the contract as it is
    (Cobalt, P+ Ex, vBrawl V4, Combo Mode).
  - P+'s older one (REX): the plugin knows its stage select design.
  - P+ codes but **no Syringe** (Brawl Minus): our copy of the card needs Syringe's boot code and
    `sy_core.rel` as well. Section 9.
  - Only Gecko codes on a plain disc: no. Other Games is the way to play it.
- [ ] **The contract** (`build.h`): a character select slot table behind Brawl's own lookup, one of
      the stage select designs `build.cpp` knows (P+'s two and Project M's), the File Patch Code's folder. `test_build_profile.py` says so in
      about two minutes, and Dolphin's log names what is missing.
- [ ] **Do its makers know, and is there someone who plays it?** The stage lists, stocks, time and
      banned characters should come from a player of the mod. The first lists of
      Cobalt, vBrawl and Combo Mode were all changed after players saw them.

## 1. Which build it is

- [ ] Card folder and keys: `harness/tools/mod_template.py` prints both keys (one per launcher file).
- [ ] Does it boot P+'s launchers or its own? Its own: `ownLauncher`, and the MMU is turned off for it.
- [ ] Are the codesets in the file folder, or a folder above? **[bug]** Combo Mode keeps them one up, so
      its key matched nothing (`f177835b8`).
- [ ] Does it have a `gc.txt`? **[bug]** vBrawl has none and EmissaryRecomp would not start (`7cd6fde2c`).
- [ ] Does it have a `NETPLAY.GCT`? Minus has only `RSBE01.GCT`, and EmissaryRecomp would not start online.
- [ ] Remember what the key does **not** cover: files under `pf/`. **[bug]** Cobalt refreshed its card with
      the same codesets and seven changed fighters; old and new cards would have been paired and
      desynced (`mod-releases.md` section 8).

## 2. mm's games table (`server/config/games.json`)

- [ ] `id`, `name`, `onlineName`, `themeColor`, `catalogId`, `folder`, `codes`, `modes`; raise `version`
      (mm plays the table with the highest one, `mod-releases.md` section 11).
- [ ] `stageSelect`: every stage id its stage select offers. **[bug]** An id means another stage on another
      build (P+'s Temple of Time is vanilla's Pirate Ship), so a list copied from P+ is wrong.
- [ ] `starters`, `counterpicks`, and `rulesets` for `ranked`, `direct`, `unranked`, `twos`.
- [ ] Legal list notes: at least five starters or there is no set; Ranked and room sets share a
      list, Unranked, Direct and a room's random draws share the casual one; 2v2 has either.
- [ ] Stocks and minutes (vBrawl plays 3 stocks, Cobalt and Combo Mode 4).
- [ ] `bannedCharacters`. See section 4.
- [ ] The mod's own tournament ruleset: its lists, `bans` (Ranked; none: two), `ledgeGrabLimit`, and moves it bans
      (Minus's `noMaxAura`). What each game works out itself goes to a match only when every player's release knows it
      (`common::rules::all_know`), or the game desyncs.
- [ ] Hazards: do its stages read P+'s hazard switch? If not, `layout.hazards: [1]` and rules with
      hazards on. **[bug]** REX, R+ and vBrawl showed a switch that did nothing (`c4cd2b1ff`).
- [ ] No hazard switch, and a Ranked stage that transforms? **[bug]** Minus's Pokémon Stadium 2 (#1049):
      `hazardStages` in the queue's rules, and the plugin stops the stage itself (`freezeStadium`).
- [ ] Auto L-cancel: does the mod have it, and is it on by default? **[bug]** Cobalt's matches had it on and
      its waiting room off (`8ce053023`); Combo Mode and vBrawl do not have it at all and showed the
      line anyway (`16e0b6ffa`).
- [ ] A new rule key must be added to `MatchRules::for_releases`, or players on an older build cannot
      start a game at all. **[bug]** vBrawl was down for them (`7ed81ab6a`).

## 3. The game's screens

Look at every one of these with a screenshot, in 4:3 and 16:9. Nearly all are numbers in `layout`.

**Menus**
- [ ] Boots to the ONLINE page, and PLAY ONLINE is on the main menu. **[bug]** REX and Combo Mode had
      removed it, so backing out left no way in (`2d5d706a1`).
- [ ] WITH ANYONE and WITH FRIENDS show their label, icon and description. **[bug]** vBrawl's textures were
      another format (`a5e31da58`); Combo Mode's globe was missing (`fb09aab13`).
- [ ] The connect code keypad has a `#` in the mod's font.
- [ ] Our words can be read on the mod's **own bar art**. **[bug]** Minus's bars are light where P+'s are dark.

**Character select**
- [ ] Our bar: status line, own code, room lines (`cssBar`, `cssText`). **[bug]** Lines hidden behind a
      taller grid on Cobalt, white text on vBrawl's white art (`b949ada14`).
- [ ] **The room bar with its icon buttons** (RULES, FFA / TEAMS, the room's lock, SIT OUT) and the tags at
      its side: the places, the accent and the tags' colours are a row in `room_bar.cpp` `LOOKS`, chosen
      by `lookOf`. A mod nobody gave a row has P+'s teal. Look at each button under the hand, at TEAMS
      and at FRIENDS (`test_rooms_ui.py::test_room_bar`, it runs on any mod). Some mods lack Brawl's
      online art (`a19039a1c`).
- [ ] **Ranked's rating and rank badge** beside the status line: the plate behind the number has the mod's
      own bar colours (`room_bar.cpp` `PLATE_INK`). **[bug]** Minus had P+'s teal plate on a dark bar.
      `test_rank_badge.py`. **A player without a rank has no badge**, and new test accounts have none, so
      pictures from the other Ranked tests never show it.
- [ ] **Room card name tags, the pencil and the sit-out spot** (`cardPlates`), the state boxes (Open,
      Closed, Choosing, Ready). **[bug]** Clicking Cobalt's pencil sat the player out; REX had no state
      boxes (`712fa9815`).
- [ ] **A joiner's screen in a team room**, seen as P3 or P4, with several characters on the cards: the
  cards, plates and state boxes in the team's colour, the number behind each portrait the slot's.
  **[bug]** Minus's name tag codes write over registers the game expects back, so some characters'
  cards turned a CPU's grey. A call of ours into `sel_char` goes through `SEL_CHAR_FN` (`room_css.cpp`).
- [ ] Where are the four cards? **[bug]** Combo Mode has two each side, and a room stacked them on each
      other (`d18c47c5b`, `cardRects`). The fix for that broke Cobalt's lowest rows (`cad6589de`): check the
      other mods again after touching this.
- [ ] A host can pick characters in the bottom rows without closing a slot.
- [ ] RANDOM draws from the mod's own roster, and the cursor comes back on your own pick after a match.
      **[bug]** Cobalt came back on the P+ main (`ea476a585`).
- [ ] The RULES rows have our labels at the right size. **[bug]** Minus's row textures have other names and
      widths, so SET and TIME LIMIT were missing or cut off.
- [ ] The menu's memory has room for what we add. Minus's character select leaves almost none.
- [ ] The RULES menu and Special Versus open, also after an opponent left mid-match. **[bug]** REX and Combo
      Mode (`450143737`, `904153a5c`).

**Stage select**
- [ ] The turn line (`sssLine`) covers neither icons nor the stage picture, and can be read.
- [ ] **Ranked's two character portraits** (`sssCards`) do not cover the icons, and exist for the mod's
      own characters. **[bug]** Cobalt's added characters had none (`048cf9978`).
- [ ] **[bug]** The portraits need the mod's `sc_selcharacter.pac` unpacked in memory. Minus's is 5.6 MB
      (P+'s 2.4 MB) and did not fit, so no portraits showed and nothing said why.
- [ ] **Each player's rank badge** on those portraits, over the plate's pencil: P+'s cards have the pencil
      at the left end, Brawl's own at the right (`sss_portraits.cpp` `badgeAt`, by `cardPlates`).
      **[bug]** Minus's had P+'s place, partly on the controller's icon.
      `test_ranked_sss_portraits.py::test_ranked_stage_select_rank_badges`, both players ranked.
- [ ] The (X) STRIKE hint (`sssHint`) if the mod has no legend of its own.
- [ ] Strikes are drawn, the legal page is right, no player strip over it.
- [ ] A set shows its stages on one page. **[bug]** Minus kept its own pages, with Pokémon Stadium 2 on the
      second (#1049). `test_ranked_sss_page.py`; REX's older design still keeps its pages.
- [ ] The room's stage switch: P+'s page or Brawl's own? They order the tiles differently and have other
      texts. **[bug]** On Minus (Brawl's own) the marks went on the wrong stages.
- [ ] Holding START as the stage select opens does not pick a random stage. **[bug]** Minus's opens fast
      enough that the press from the character select still counted.
- [ ] No stage in the pages that should not be played (`game_stages` `HIDDEN`, Combo Mode's The Pit).

**Match**
- [ ] Damage is shown. **[bug]** vBrawl's was hidden (`53c5f743a`).
- [ ] **It plays like the mod does offline.** Our match starts from our own player records, not the
      offline ones, and a mod may read a field for something else. **[bug]** Minus's input buffer is Brawl's
      handicap: ours was 0, so online had no buffer where offline has 10 frames, with every sync test
      green. Search the codeset for reads of `gmSelCharData` (`0x805A00E0` +0x10) and of the set rule.
- [ ] Names under damage, tags over fighters, pause and quit, results.

**Newer than the first mods.** Each came after the mods we had then, and is easy to forget on a new one:
- [ ] Quick chat on the character select (`test_quick_chat.py`).
- [ ] The RANDOM filter, on the mod's own grid (`test_random_filter_view.py`).
- [ ] The name tag list and tags over the fighters (`test_name_tags.py`), slot colours
      (`test_online_slot_colours.py`).
- [ ] The stars for games won in a room.
- [ ] Skins, the Stages tab and the Music tab: which of the mod's slots, stages and songs they may change.
      `test_skin_on_a_mod.py`, and the `on_a_mod` tests of `test_stages.py` and `test_music.py`, all without
      `PPHARNESS_GAMES_FILE` (they play on Battlefield and Final Destination). Stage skins play online only on
      code that is proven (`stages.md` §1.1).

A new drawn feature in the plugin gets a line here, with the test that shows it on a mod.

## 4. Characters

- [ ] **How are hidden characters picked?** Every mod so far does it differently: hold L while hovering
      (REX), L with X or Y (Combo Mode), L held on the lock-in (Cobalt), extra fighters on RANDOM (Combo
      Mode), Sheik and ZSS on Brawl's own card (vBrawl). **[bug]** Each needed its own code before the pick
      online was the character shown (`22ca7397c`, `d2c1c2ea8`, `984bd524c`, `9102a0041`).
- [ ] **Which of those must be banned?** Giga Bowser and Wario-Man always are. List every hidden form with
      its id and ask: a Final Smash form? unfinished? files missing? **[bug]** Cobalt's `knucklesc` has no
      fighter folder and crashes; Combo Mode's Olimar and Greninja crash (`72f01ee83`, `fdaf7b1d3`).
- [ ] Ban by character kind, and check the ban also stops the slot's second id. **[bug]** Combo Mode's
      Wario-Man got past it and hung the waiting room (`984bd524c`).
- [ ] Alt costumes held with Z or R: every fighter that has one also has its Etc file. **[bug]** Cobalt's
      Zero froze a Ranked set (`3147f0edf`).
- [ ] Two fighters that share one module (solo Pokémon). **[bug]** Crash on Combo Mode (`580a5e249`).
- [ ] Every fighter loads with sound. **[bug]** Cobalt's Robin was silent (`2234b4319`).
- [ ] A Final Smash can't start without a Smash Ball (`layout.finalSmashGuard`, `b3b1c2a88`). Only for the
      mod that needs it: on for everyone, it broke Cobalt's Sora (`0d8ce3ae0`).

## 5. Stages

- [ ] The waiting room's stage (kind `0x37`) exists on the card. **[bug]** REX Raturdays had taken it out:
      a black void (`f27ea1387`).
- [ ] **The waiting room loads at all.** **[bug]** Minus has the waiting room's HUD file on its card, and the
      game read it one byte short and crashed. P+ and the others leave that file on the disc.
- [ ] Every stage the stage select offers has its `.asl` file. Minus's Princess Peach's Castle has not.
- [ ] Random stage variants all have their files. **[bug]** Cobalt's Shadow Moses, one load in six
      (`5dd5de0e2`).
- [ ] Nothing on a stage reads the PC's clock. **[bug]** REX's Fancy Ruins desynced at once (`a28eed38e`).
- [ ] Break the Targets has a list per fighter (`f33798bf8`).
- [ ] The casual list matches the mod's own default random switch (`c068252c5`).

## 6. Staying in sync

- [ ] A Direct set of three games, a Ranked set and a four-player room: 0 desyncs.
- [ ] A sync test over the **whole roster** and every legal stage, not two characters.
- [ ] The barrier passes when the two players' **saves differ**: sound settings, unlocks, tags.
      **[bug]** vBrawl's first real matches all ended before the countdown: volume (`4c2fb574d`), then
      Assist Trophy unlocks (`bc365c814`). Our tests did not see it, as both sides had one save.
- [ ] The netplay Code Menu has its lines where the add-ons look. **[bug]** Cobalt played online with twelve
      mechanics switched on (`51e4cb756`).
- [ ] The Code Menu still opens offline (`269397231`).
- [ ] Codes that read a controller directly, or leave a screen on a button combination (L+R+A on the
      stage select): each player's game must do the same thing. Search the codeset's source for them.
- [ ] Movesets that point at the wrong memory. **[bug]** Master Chief's up tilt (`7518f791f`).
- [ ] Codes and scripts that read memory nothing wrote: a word where the game keeps a halfword or a byte
      (`lwz` on a pointer Brawl reads with `lha`/`lbz`), a script's variable past its article's array.
      **[bug]** Minus's Buffered Dashes and Dr. Mario's pill (`brawl-minus.md` §5). Our tests are blind to
      these: two harness Dolphins have the same leftovers. Play a clean game back with the leftovers changed.
      The same for fighters: P+ gives one 100 ints, 74 floats and 128 flags (`LA-*`); a script that uses a higher
      number reads the rest of its port's record at `0x935F0000`, which no build resets. **[bug]** REX's Zero and
      Shadow. The session zeroes the records at the start of a match, where the build has P+'s code for them.
- [ ] The rollback memory list covers the heaps the mod added or enlarged.
- [ ] Nothing to do for the skipped corrections: they are on for Project+, Cobalt and REX 0.5 only, a new mod or a new
      REX plays without them. To add one: `TestedBuild` in `InputEquivalence.cpp`, after playing recorded games back
      with pads that count as the same (`gameplay-rollback-status.md`, "Corrections the game cannot see").

## 7. The launcher and website

Every one of these is a list a new mod has to be put in:

| What | Where |
|---|---|
| Stage names, icons, pages, hidden stages | `common/src/game_stages.rs` and `src/common/game_stages.ts` (both) |
| Special Versus and L-cancel rows | `game_special.rs` and `game_special.ts` (both) |
| Stock icons of the mod's own characters (BrawlEx) | `src/common/game_characters.ts` |
| Character names | the same; replays, profiles, Spectate and match history read them |
| Skins: slots a skin must not use | `crates/skins/src/fighters.rs` |
| Home's chip, its art and order | the catalog (`tools/games/games.py art`, `home`) |
| Ruleset pages on the website | `website/r/games.js`, made by a launcher test: run it with `-u` |
| Credits | `credits.ts`, `README.md` and the website's FAQ, kept the same |
| Recorded test answers | the `golden` files: `common` `online_games.json`, `dolphin_mods` `leaves.json` |
| Tests that list every game | `online_games.test.ts`, `home_games.test.ts`, `profile_games.test.tsx`, `plus_family.rs`, mm's `games.rs` |

- [ ] Fixes our copy of the card needs are files made by code that looks at what the card has
      (`dolphin/src/manager/cards.rs`), never by the mod's name.
- [ ] The mod's name is what its players call it.

## 8. Getting it out

- [ ] In the catalog with its card, launcher file and **its makers' save** (their rules, items off).
- [ ] Launchers read mm's games table from the server, so a launcher **already out there** lists a new mod the
      moment mm has it, without the card fixes the mod needs. If it needs any, mm's entry goes out after
      the launcher release that has them.
- [ ] Released launchers must not offer it before they can play it (`mod-releases.md` sections 7, 8, 11).
- [ ] EmissaryRecomp: does it start, find the plugin, play a match and have sound? The online core's
      hooks work only in functions the recomp interprets, which it did for the main loop because P+'s
      codes patch it. Minus's do not: the game ran and the core never did. A change in `core/` or in
      the recomp reaches players only with a recomp release, and until then the mod must open Dolphin.
- [ ] Order: server first, then launcher, then catalog; for a mod whose card needs a fix, launcher first.
- [ ] Watch the first day's matches for games that end at the start: that was vBrawl's launch.

## 9. A mod without Syringe

See `docs/design/brawl-minus.md` for the first one.

## 10. How to test it

1. `mod_template.py` makes the template, `test_build_profile.py` checks the contract.
2. `mod_suite.py --template` runs the online tests on it; compare with P+ as the control.
3. Go through section 3 with screenshots. The suite does not see art that overlaps: nearly every
   layout bug above was found by a person looking.
4. Have two people play it on two PCs with their own saves.
5. Tests written for P+ may have P+'s stages, strike marks or rating in them. Before calling a failure the
   mod's, run the same test on P+ and see whether the expected value is P+'s own data
   (`harness/tests/mod_adapt.py`).
6. A skipped test is not a passed one. The Ranked tests skip a mod unless the file says otherwise
   (`pplus_only`), which hid that nobody had seen the rank badges on Minus. "Video backend not usable
   here" also means the game did not boot: Minus with a cut `sy_core.rel` gave exactly that.
7. Brawl plays a sudden death when a time-out finds equal stocks; P+ decides it by damage. Online our core
   decides it for every build, but offline tools (`gprb_sweep.py`) stop there on a build without P+'s code.
8. After a fix, run the suite on the **other** mods too. Combo Mode's card fix broke Cobalt's
   character select, and its Final Smash fix broke Cobalt's Sora.
