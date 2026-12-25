# One plugin for every Brawl build (research, 2026-12-05)

Branch `plugin-every-build` (worktree `D:\code\peb-wt`), on top of PR #87 (`pr/87`, 5cc6ffad9:
PR #59's "Add online play and replay playback for Cobalt, Project+ Ex and REX" + "Add a game
switcher and Ranked for Cobalt and REX"). Not merged anywhere; PR #59 and #87 untouched.

Sarah's card (2026-12-05, from card 1266): what the plugin does in P+ compared with the mods, what
it can't do, whether we can stop it taking P+'s plugin space, make one plugin work for every build,
get it into vBrawl, and whether there is a generic layer under a unified plugin.

## 0. Short answer

1. **P+'s heap problem is already solved by PR #87's loader, and it works.** The latest push of
   PR #59 (40a4ba27a, which #87 contains) no longer links the plugin into Brawl's Network heap: the
   loader makes a pool of its own in the MEM2 that IOS keeps on a real Wii and that Dolphin and
   EmissaryRecomp never use (past the game's MEM2 end, `0x93620000`..`0x93800000`), for every
   build, P+ included. The card's premise (+7,444 bytes in P+'s Network heap, over the limit) was
   PR #59's 11-30 version. Measured here (section 3): on the Direct CSS main's plugin leaves
   **5,440 bytes** over FitSamus27.pac's block; PR #87's leaves **224,480** (the heap is one free
   block of 1,320,704 bytes). P+'s plugin costs the Network heap nothing. The PR's docs, its
   `build.sh` comments and budget still describe the Network heap; the budget check printed
   nonsense on Windows (no `llvm-size`): fixed on this branch.
2. **With that, one plugin file can serve every build.** The three plugin files of the PR exist
   only to keep REX's 14.5 KB out of P+'s Network heap. That reason is gone. The REX variant (every
   switch on) is a superset that finds everything by what the running game has: run on P+ it
   meets the contract and plays a 3-game Direct set, and Samus's and Link's biggest costumes load
   online; the same file plays Cobalt's and REX's sets too (section 4). So: build one
   `PPOnline.rel` with every switch, drop the `plugin` field, the per-variant files and the
   "wrong plugin" lock.
3. **vBrawl is closer than we thought.** Brawlback's vBrawl V4 card (`vBrawl_V4.raw`, the one its
   client ships) is built on P+'s code base: Syringe, the File Patch Code (`/vBrawl/`), BootToCSS,
   the Code Menu, the ASL Helper, P+ Ex's hook type, and a `pf/plugins` folder. Our plugin,
   unchanged, loads there, meets its contract and played an online game in sync (section 5). Seen
   missing: our bar on its vanilla-art CSS. Plain discs and vBrawl V3 have no Syringe at all.
4. **Keep the game-side logic in the plugin; don't move it into Dolphin.** The plugin is the one
   thing both engines (Dolphin and EmissaryRecomp) load from the card, so it is what "update once,
   every build gets it" actually means. Moving detection or features host-side (Dolphin HLE,
   Dolphin-passed addresses) would need a second implementation in the recomp, a protocol between
   them, and recomp releases in lock step; it saves at most a few KB that no longer matter
   (section 6).

The generic layer Sarah asked about already exists in the PR in its first form: `Build`
(`build.cpp`) reads the running game's own tables by what is there (the adapter), mm's games table
holds policy and placement numbers (per-build data, no code), and the plugin above them is one
source. What this research adds: the measurements, one binary instead of three, and vBrawl V4 as
one more build of that model (an entry in the games table, its `layout`, a harness adaptation),
not a new kind of support.

## 1. Inventory: what the plugin does on P+, and on each build

Sources: main's `docs/game-code.md`, PR #87's `docs/design/pplus-mods.md` and `docs/game-code.md`
section 11 (the PR author's runs on Linux, 2026-11-16/17: of 190 scoped online tests P+ 172
passed, Cobalt 170, P+ Ex 166-170, REX 163-165, each with the same 16 failing on main), and this
branch's own runs (section 4). "Policy" means mm's games table turns it off for that build, not
that the code can't.

| What the plugin does (P+) | Cobalt 1.34 | P+ Ex 1.8 | REX 0½ HF1 | Why / what it took | vBrawl V4 |
|---|---|---|---|---|---|
| Boot straight to the ONLINE page, no save prompt | yes | yes | yes | REX: its NETBOOST.GCT has an older BootToCSS of its own (default `sqVsMelee`, one held-button case, no Start case), taken as P+'s since 2026-12-09: every case of it goes online (boot_menu.cpp `BOOT_REX`; before, REX and Raturdays stayed at their Versus CSS); a build with no BootToCSS: any `sqBoot` next sequence but `sqVsMelee` goes online (`PPON_OWN_BOOT`) | yes (its own launcher, as REX) |
| ONLINE / WITH FRIENDS / WITH ANYONE pages, WFC login faked, modes locked when logged out | yes | yes | yes | REX moved PLAY ONLINE off its main menu: put back (`restore_online.cpp`) | yes |
| Connect-code keypad, recent codes | yes | yes | yes | REX's keypad font has ASCII `#`, not `＃` (`other_fonts.cpp`) | a code typed and connected (the Direct set) |
| Direct 1v1 (sets, loser's pick) | yes | yes | yes | | game 1 in sync (section 5) |
| Unranked + waiting room | yes | yes | yes | own pairing per build (mm) | not run |
| Ranked (strikes, set SSS, both portraits, ping check) | yes (12-04, own rating) | **policy: off** | yes (12-04, own rating) | Ranked's `pplus_only` tests (SSS page, portraits, hold B, ping check) are skipped on every mod: Ranked on mods is checked by `test_online_ranked` only | – |
| 2v2 queue, pair room | **policy** | **policy** | **policy** | "too few players for a doubles queue"; tests `pplus_only` | – |
| Rooms: 4-panel CSS, open/close, public/private, sit out, teams/FFA, stock control, room sets, anyone picks, win stars, name tags menu | yes | yes | yes | Cobalt: its card's pencil is in Brawl's plate (`layout.cardPlates`); REX: no online art on its CSS, so the room's buttons are Brawl's own read from the disc (`button_art.cpp`; words where those cannot be had, `word_buttons.cpp`; `layout.cssBar/cssButtons`) | not run |
| Room RULES menu, rules pages, Special Versus | yes | yes | yes | REX: the menu is rebuilt the vanilla way from its main-menu archive, in Fighter1Resoruce's pool or the next fighter heap with room (`rebuild_rules.cpp`; Combo Mode too) | not run |
| Stage select: legal stages, stage switch, set strike page, Anyone picks cursors | yes | yes | yes | REX: P+'s older stage select design (`old_stage_select.cpp`), stage kinds published to Dolphin; Cobalt: turn line placed by `layout.sssLine`; Sectonia's Gem not listable (alternate of a slot) | START (random) on the stage select worked |
| Alt costumes (Z / R on START), slot colours | yes (hidden alt sets) | yes | none on REX's card | BrawlEx's Hidden Alt Costume Sets (`brawlex.cpp`) | – |
| RANDOM | yes | yes | yes | BrawlEx roster file; REX moved it to MEM2 (`PPON_MOVED_ROSTER`) | not run |
| Per-player name tags, controls, rumble; names under damage; name tags over fighters | yes | yes | yes | Brawl's own structures (DOL): no per-build code | not run |
| Pause rules, pause quit, HOME ban, DISCONNECTED, desync detect/recovery, start-of-match hotkeys | yes | yes | yes | DOL hooks + Dolphin | not run |
| Any screen shape (camera, HUD) | yes | yes | yes | DOL hooks | not run |
| Quick chat, font fallback glyphs, screen shake off | not checked | not checked | not checked | generic code (DOL, MuMsg), expected to work | not run |
| Red flash on missed L-cancel | not checked | not checked | not checked | rides P+'s L-cancel hook (`0x8087459C`) and P+'s landing counters: P+ v3.2 lineage only; vanilla Brawl has no L-cancel | no (no L-cancel) |
| Potato mode, Project Punch | **policy** (P+ only) | **policy** | **policy** | | – |
| Own song odds (#443, My Music tracklist) | not checked | not checked | not checked | reads the build's tracklist files | – |
| Replays (record, play, render) | yes, when the mod's card is in Other Games | yes | yes | INFO carries `build.gameBuild`; `mod:<id>` releases | – |
| Spectating | **no** | **no** | **no** | the spectator's Dolphin runs P+'s card; a mod's match is never listed | – |
| EmissaryRecomp | yes | yes | yes | the recomp boots the same card + `NETPLAY.GCT`; REX needs Dolphin's ECID SPRs in the interpreter (PR's note) | not run |

What a build needs from us, as the PR's model puts it (`pplus-mods.md` section 0): the plugin's
**contract** (P+'s CSS slot table behind Brawl's lookup, one of P+'s two stage select designs, the
File Patch Code's folder), **policy** (mm: modes, stage lists), **placement** (mm: `layout`
numbers where its menu art differs) and **delivery** (launcher: which file boots it, MMU off for
REX). The plugin has no per-build list and keys nothing to a build's name.

What it can't do today, whatever the plugin: spectate a mod (spectator Dolphin on P+'s card),
Ranked's P+-only test coverage on mods, Sectonia's Gem in a list, and anything for a build that
does not meet the contract (vanilla discs with only Gecko codes: the plugin locks its
online modes, or never loads without Syringe). Brawl Minus was one until 2026-12-24: the launcher adds
Syringe to its card (`brawl-minus.md`).

## 2. The heap, as it stands

Where the plugin's bytes go (`gfModule::create` asks = REL header fixSize + .bss + 0xCC;
`tools/gamecode/plugin_asks.py`):

| Build of the plugin | Loader (Syringe heap) | Plugin | Plugin goes to |
|---|---|---|---|
| main 964203500 | 6,580 | **218,988** | Brawl's Network heap |
| PR #87 `PPOnline.rel` (P+) | 4,008 | 225,496 | PPOnline pool |
| PR #87 `PPOnline-pex.rel` | 4,008 | 227,480 | PPOnline pool |
| PR #87 `PPOnline-rex.rel` (every switch) | 4,008 | 240,036 | PPOnline pool (REX: after the Network heap the loader makes) |

The pool (PR #87 `PPOnlineLoader/loader.cpp pluginHeap`): from the game's MEM2 end (`0x80003120`,
`0x93600000` under Brawl's IOS) + 128 KB, 1 MiB, capped at the 56 MiB MEM2 BAT end
`0x93800000` (REX, which makes its own Network heap there first: 641 KB). Dolphin's IOS memory
values for these IOS versions (36, 56, 58, 61) end at `0x93620000` (`IOS/VersionInfo.cpp`), the
PR's author measured the area all zero after boot in Dolphin and the recomp, and the game's arena
ends below it. The rollback region set is unchanged: the plugin's `.data`/`.bss` are taken by
`rel_data` wherever the module sits (`GameplayRollback.cpp ResolveRegionSet`). The
hook thunks moved from the loader's `.bss` (3.6 KB of the Syringe heap) to 2 KB of the Thread
heap (low alias reachable).

On a real Wii IOS lives there. Nobody plays our plugin on a Wii (online is Dolphin and the recomp
only), but a card copied to a Wii would likely crash: worth one line in the docs, and the loader
could refuse the pool when that memory is not all zero (a Wii's IOS uses it).

## 3. Measured: the Network heap on P+

`harness/tests/test_plugin_pool.py` (new): one game, logged in, main menu → ONLINE page → Direct's
CSS; walks the Network heap's blocks and finds the plugin module. Dolphin = this branch's
NoGUI (`run/bin/peb`), P+ v3.2.1 template.

| Plugin | Where the module is | Network heap, largest free block (main menu / ONLINE page / Direct CSS) | Over FitSamus27.pac's 1,096,224 on the CSS |
|---|---|---|---|
| main 964203500 | Network heap, 219,040-byte block | 1,012,384 / 1,012,384 / 1,101,664 | **5,440** |
| PR #87 P+ | `0x936E8F40`, PPOnline pool | 1,231,424 / 1,231,424 / 1,320,704 | **224,480** |
| PR #87 REX variant on P+ | `0x936E5660`, PPOnline pool | 1,231,424 / 1,231,424 / 1,320,704 | **224,480** |

(The menus' own copies, ~88 KB, are in the heap on the menus and freed before the CSS: bug #75's
fix. On the CSS only Brawl's `muWifiInterfaceTask`, 4,224 bytes, is left.)

`test_online_big_costumes.py` (Samus's FitSamus27.pac on one machine, Link's FitLinkAltR.pac on the
other, online) passes on P+ with the REX-variant plugin, whose 240,036 asks would be far over the
Network heap's measured pass (221,680) if it were still there.

## 4. Prototype: one plugin for every build

The prototype is the PR's REX variant (`VARIANT=rex`: `PPON_BRAWLEX`, `OLD_STAGE_SELECT`,
`MOVED_ROSTER`, `MODELS_BY_NAME`, `OWN_BOOT`, `WORD_BUTTONS`, `RESTORE_ONLINE`, `REBUILD_RULES`,
`OTHER_FONTS`), put on every build's card. Each switch's code already decides at run time from
what the game has (no online art on the CSS → words; ONLINE button off screen → moved back; the
build's own rules button not Brawl's → rebuilt; `RSTC` not in the task → at the branch's address;
...), so on P+ it should do exactly what P+'s own plugin does.

Results (`PPOnline-rex.rel` of PR #87, frozen copy; this branch's Dolphin and servers; each a
two-instance online run on this PC):

| Build | The plugin's profile (Dolphin's log) | `test_build_profile` contract | Direct set, 3 games (`test_direct_set_under_the_gameplay_session`) |
|---|---|---|---|
| P+ v3.2.1 | stage select P+ v3.2's, alt costumes P+'s, Code Menu yes, alternate stages yes, plugin rex; meets the contract | profile identical to P+'s own plugin's but `plugin: rex` (the test pins `pplus`: expected) | **pass**. A first run, whose 3 games all played with 0 desyncs, failed only its last check (accounts' log of game reports: Dolphin's reports got `HTTP 0` and were retried late, the loopback stalls of `reference-ipv4-loopback-stalls`); the rerun and PR #87's own P+ plugin as control both pass |
| Cobalt (local card, key `Cobalt:d6390b24...`: not the listed 1.34, added to a local games table) | meets the contract | **pass** | **pass**: 3,452 / 1,757 / 935 frames, 0 rollbacks, 0 mismatches |
| REX 0½ HF1 | meets the contract | **pass** | **pass**: 2,874 / 1,530 / 1,277 frames, 0 mismatches |
| vBrawl V4 | stage select P+ v3.2's, alt costumes none, Code Menu yes, alternate stages yes; meets the contract; 42 characters | **pass** | game 1 in sync (section 5); the harness's trace check stopped the set |
| P+ Ex 1.8 | not run: no P+ Ex card on this PC | | |

Also on P+ with it: `test_online_big_costumes.py` **pass**, `test_plugin_pool.py` pass (table in
section 3).

What collapsing to one file means (not done on this branch, a follow-up if Sarah agrees):

- `variant.h`: one set, every switch on; `PPON_VARIANT` 0. `build.cpp profile()`: the `0x800`
  "another kind's plugin" check goes (it can't happen).
- `build.sh`, CI's plugin job, `stage-plugin.js`: one file (`PPOnline.rel`), one manifest.
- `server/config/games.json` `plugin`, `mm::games`' variant list, the launcher's
  `defaultPluginLocation(env, build.plugin)` / `pluginFileName`, the harness's `plugin_variant()`
  / `plugin_map()`, `test_another_kinds_plugin_locks_the_online_modes`: gone.
- Risk: a switch's detection firing on a build it was not written for. Each is a check of what the
  game has, not of its name, and P+ is the case every one of them was written against ("does
  nothing on P+"); the suite on every build is what proves it, as today.
- Cost: P+ carries 14.5 KB more in its own pool (1 MiB), nothing in any game heap. Build time: a
  clean `build.sh` of all three variants took 14.7 s here (16 threads, while a test ran), so
  about 5 s per variant. N variants is not a CI or build-time problem either way; one file is a
  simpler launcher, catalog and harness.

## 5. vBrawl

Two different things are called vBrawl:

- **vBrawl V3** (`Brawlback-Team/vBrawlLauncherReleases`, 2022): a 4.4 KB `RSBE01.GCT` of Gecko
  codes, `gc.txt` and nothing else on its card: no `pf` folder, no `common2.pac` for sy_core, so
  no Syringe plugin can load (its codes were not read further).
- **vBrawl V4** (Brawlback's client, `GameConfigs/vbrawl/vBrawl_V4.raw`, 702,545,920 bytes, booted
  by `vBrawl Netplay Launcher.dol`): its `/vBrawl/NETPLAY.txt` is P+'s framework with vanilla
  gameplay: `Community/Syringe.asm`, `Project+/FilePatchCode.asm` (folder `/vBrawl/`),
  `Project+/BootToCSS.asm`, `CodeMenu/Net-CodeMenu.asm`, `ProjectM/CSS.asm`,
  `LegacyTE/ASLHelper.asm`, `Netplay/Net-StageFiles.asm`, `Rex/Rules.asm`, `P+Ex/AllStar.asm`,
  `Net-MultiGCT`. `pf/plugins` holds `lavaGameTweaks.rel`; `pf/system` has `common2.pac` (sy_core).

Run here (section 4): a harness template of the V4 card with its own launcher DOLs
(`mod_template.py --offline-launcher/--netplay-launcher`), a games table entry for its two keys
(`vBrawl:0e607171...` netplay, `vBrawl:4e5d9791...` offline), and the one plugin on its card
**unchanged**:

- Syringe loads it beside vBrawl's own `lavaGameTweaks` plugin; it links into the PPOnline pool
  (`0x936E5660`) and meets the contract: "stage select P+ v3.2's, alt costumes none, Code Menu
  yes, alternate stages yes ... it meets the plugin's contract", 42 characters.
- Boot to the ONLINE page, WITH FRIENDS, Direct's CSS, the connect code, the stage select's random
  pick and a whole online game: game 1 of the set played to "GAME!" on both machines, 0
  rollbacks, 0 desyncs, 8,966 confirmed checksums equal
  (`E:\brawl-online-testing\peb\shots\vbrawl\02-online-page.png`).
- The set stopped there on the harness's own frame-trace check: it compares trace rows up to the
  session's last frame and forgives rows after the game-set frame it finds; on vBrawl it finds
  none (`game_set_frame 0`), and the default RNG word differed at frame 1530, 5 frames after the
  session ended at 1525 (game set), when each machine runs alone. A harness adaptation
  (`mod_adapt`), not a desync.
- **Seen wrong:** the online CSS has none of our bar (own code, "Press START to enter code",
  status): vBrawl's CSS is vanilla art and the bar still shows Brawl's own rule line
  ("-man survival test!", `E:\brawl-online-testing\peb\shots\vbrawl\03-css-direct.png`).
  It needs `layout.cssBar` numbers (as REX has), or the models-by-name path misses vanilla's rule
  model: not looked into.
- Not run on vBrawl: rooms, Unranked, Ranked, the waiting room, replays.

What vBrawl (V4) would need beyond that, from what the plugin knows today:

- Mods' plumbing it already has: a games table entry (`folder: vBrawl`, its two keys, `ownLauncher`
  for its launcher DOLs), its own stage lists and rulesets, `layout` numbers if its art differs.
- The plugin's contract: nothing missing on V4 (above). On a build where `Build` reports a piece
  missing, that piece is one more design in `Build` (a vanilla stage select, Brawl's own roster
  when there is no slot table), not a fork.
- Brawlback crossplay is a separate thing: Brawlback's vBrawl rooms run their Dolphin and their
  codes; our plugin would be on our card copy only, as for every mod.
- Plain Brawl discs with Gecko codes only (our Other Games "Super Smash Bros. Brawl" built-in,
  vBrawl V3) have no Syringe. Giving them one means delivering a small base codeset (Syringe core
  loader + File Patch Code + Net-MultiGCT, as Brawlback's `game-code/sd-card/vBrawl/gc.txt` does
  for upstream Brawlback-Online) through Dolphin's CardCodes (`project-sd-only-mods`) and a card
  with `/<folder>/pf/system/common2.pac` for sy_core. That is "make a vBrawl V4", which Brawlback
  already ships: better to target V4 than build our own.

## 6. The designs, compared

| Design | P+ game-heap cost | One plugin for all | vBrawl | EmissaryRecomp | Risk / cost |
|---|---|---|---|---|---|
| **A. Own pool in IOS-reserved MEM2** (PR #87's loader) | **0** (module), Syringe heap −2.5 KB, Thread heap +2 KB | enables it (size no longer matters) | same loader works where Syringe runs | same memory map, untouched there (PR author measured; REX plays on it) | Wii-only memory: a card copied to a real Wii would likely crash (no player does this). Pool capped at the 56 MiB BAT: 1 MiB (641 KB on REX) |
| **B. One binary, runtime switches** (REX variant everywhere) | 0 (in A's pool); +14.5 KB in the pool | **yes** | a vanilla design in `Build` is one more case, not a variant | nothing changes | detection misfires on a build it wasn't written for; covered by the per-build suite, as now |
| C. Dolphin detects the build and passes addresses in (no table reader in the plugin) | saves ≤3.6 KB (`Build::` is 3,630 bytes of code) | no change | Dolphin-side vanilla detection instead of plugin-side | **the recomp needs the same code**, in its own release | plugin ⇄ host protocol and version lock: a recomp release that lags can't run a newer plugin's builds. Not worth it now that A removed the size pressure |
| D. Move features into Dolphin (host hooks / HLE) | whatever moves | n/a | could work on builds without Syringe (Dolphin patches the game) | **second implementation** in the recomp (its interpreter/patch layer) | rollback: host-side state is outside the region set; menus call game functions, which a host can't do cheaply; two copies of every feature. Only sensible for small, stateless things (a code patch Dolphin already does, like CardCodes) |
| E. Load features on demand / other heaps | — | — | — | — | moot after A: the pool has ~800 KB free with everything loaded |
| F. Thin per-build adapter REL under one plugin | 0 in A's pool | yes, but two files per build | adapter per build | loads like the plugin | a second module and ABI between them, for code that is 3.6 KB today; `Build` + mm's numbers already are the adapter |

**EmissaryRecomp** loads the plugin exactly as Dolphin does: it boots the same card copy, the
codeset's Syringe loads `sy_core`, which loads our loader, which links the plugin; the plugin's code
runs in the recomp's PowerPC interpreter (it is not part of the translated disc). So everything in
the plugin works on both engines with one update, and anything moved host-side would have to be
written twice. The interpreter also means the plugin's per-frame hooks cost the recomp more than
Dolphin; that is the one argument for host-side code, and it is a performance question, not a
memory one.

## 7. Recommendation

1. Take PR #87's loader as the answer to P+'s heap (it is correct and measured). Fix its docs:
   `pplus-mods.md` section 0 ("in memory: Network heap"), `docs/game-code.md` section 2 ("Heap
   budget"), `build.sh`'s comment and budget (this branch: asks from the REL header, works on
   Windows), the memory note `project-plugin-heap-margin`.
2. Ship one plugin file (design B on A): the REX variant's switch set for everyone, `plugin` out of
   the games table. The per-build suite stays the safety net.
3. Keep `Build` (plugin-side detection) + mm's games table (policy, placement) as the generic
   layer. No Dolphin-side detection, no host-side features, no adapter REL.
4. vBrawl: target Brawlback's vBrawl V4 card, which already has P+'s framework and meets the
   contract as it is: a games table entry (folder `vBrawl`, its two keys, `ownLauncher`), its
   stage lists, the CSS bar's `layout`, and the harness's game-set marker; then the suite on it.
   Plain discs (V3, our built-in Brawl) stay Other Games' whole-machine rooms.

## 8. Checks run here

All on this PC (Windows 11, 16 threads), DolphinNoGUI built from this branch
(`dolphin/build/peb`, copied with `Sys` to `run/bin/peb`), servers from this branch
(`server/target/debug`), instances on C:, plugins frozen in `E:\brawl-online-testing\peb\rel`.

- `tools/gamecode/plugin_asks.py` on main's and PR #87's three plugins (section 2).
- `test_plugin_pool.py` with main's plugin, PR #87's P+ plugin and the REX variant (section 3).
- P+ with the REX variant: `test_plugin_pool`, `test_online_big_costumes`, `test_build_profile`
  (profile as expected), `test_direct_set_under_the_gameplay_session` (section 4); control: the
  same set with PR #87's own P+ plugin, pass.
- Cobalt, REX, vBrawl V4 with the REX variant: `test_build_profile` contract + the Direct set
  (section 4). Logs in `E:\brawl-online-testing\peb\logs`.
- `game-code/build.sh` (budget now in asks): P+ 225,496, pex 227,480, rex 240,036.

Not run: P+ Ex (no card here), the rest of the suite per build (`mod_suite.py`: ~25 min per build
on a 32-thread PC, several hours each here), EmissaryRecomp with the pool (the PR author's note
that the recomp leaves that memory alone and plays REX was not re-checked), a real two-PC match.

## 9. Questions for Sarah

1. PR #87 already moves the plugin out of P+'s Network heap into memory a real Wii's IOS uses
   (Dolphin and the recomp leave it empty). OK to rely on that, knowing a card with our plugin
   would not work on a real Wii?
2. One plugin file for every build (REX's superset, ~14.5 KB bigger, in its own pool) instead of
   three: go ahead? It removes the `plugin` field and the "wrong plugin" lock.
3. vBrawl: is the target Brawlback's vBrawl V4 card (P+'s framework; it comes in their client's
   release zip, which our Brawlback crossplay set-up already fetches), or a plain disc with codes?
   V4 already played an online game with our plugin; a plain disc needs a base codeset we'd ship
   ourselves.
4. PR #87's docs still say the plugin lives in the Network heap, and its budget check is wrong on
   Windows. Fix that on our side when #87 is merged, or would you rather tell its author?
