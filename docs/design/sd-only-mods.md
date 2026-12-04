# Mods that are only an SD card

_2026-12-04. Sarah's board: "how did old original brawl mods work when they didn't have any sort of boot / game .elf/.dol? a lot of people wanna play old mods but ALL they have is an sd.raw"; then "could we make the launcher optional, and when it does, we could look in the sd.raw for the launch codes??? do we need to bundle some sort of gecko or loader for that, or can we do it ourselves? can we make it support other games rooms, and even potentially ship it through the catalog?"; on the recommendations below: "i agree with all your recommendations"._

## 1. How those mods ran

A Brawl mod is a Gecko codeset and the files it reads from the SD card. Before mod launchers, a general loader booted the plain disc with the codes:

- **Gecko OS / USB Loader GX:** `sd:/codes/RSBE01.gct`, with `sd:/gameconfig.txt` saying where the code list goes in memory (`codeliststart`, `codelistend`), which game function runs the code handler (`hooktype`), and words to patch first (`poke`, `pokeifequal`).
- **The Brawl Mod Loader** (P+, PM, REX, Cobalt's launchers): the same thing from the mod's folder, `/<mod>/RSBE01.GCT` or `NETPLAY.GCT` with `/<mod>/gc.txt` in the same format.
- The codes include the file replacement code (files read from `/<mod>/pf/...` before the disc) and, for cards over 2 GB, the SDHC extension.

So a player with "only an sd.raw" usually has the whole mod; what is missing is the loader. The card that prompted this ("Super Smash Bros. Universe 3.0", PM 3.6 + BrawlEx, about 250 fighters, 8 GB) is Gecko OS's layout and carries Gecko OS and USB Loader GX themselves.

## 2. Decisions

| # | Topic | Decision |
|---|---|---|
| 1 | Which codeset | A mod folder's netplay codes first (`NETPLAY.GCT`, else `<game ID>.GCT`, with its `gc.txt`, else the card's `gameconfig.txt`), folders in name order; then Gecko OS's `/codes/<game ID>.gct` with `/gameconfig.txt` (or `/codes/`, `/config/`). A card with several: Add a game lists them, the first picked. `NETBOOST.GCT` / `BOOST.GCT` are loaded by the codeset itself. |
| 2 | Launchers | A game with a launcher boots it, as before: the card's codes are used only when the launcher is empty. |
| 3 | Room codes | The Codes button's codes run after the card's, in the card's list (up to `codelistend`). |
| 4 | Add a game | Under the SD card: "Codes" and the codeset's `.gct` path, a picker when the card has several, "None" when it has none for the game. Nothing with a launcher. New string: "None" (`cardCodesNone`), the same word as Profile and Rulesets; "Codes" and "Loading…" are the Codes dialog's. |
| 5 | Catalog | A game with no `launcher` and a `cardCodes` field (§4.1); publishing strips the card's homebrew; a game is published only with the two-player sync test it passed. |
| 6 | Other games | Later. Dolphin's side already finds any game's hooks; the launcher looks only on Brawl's (`RSBE01`) cards. |

## 3. Dolphin (`Core/CardCodes.cpp`)

`-C Dolphin.Core.CardCodes=<.gct>` and `-C Dolphin.Core.CardCodesConfig=<gc.txt>` (files on this computer; the launcher copies them out of the card at each start into `<User>/CardCodes/`). At a Wii disc boot, after the apploader (PC at the game's entry), `CardCodes::InstallAtBoot`:

1. Dolphin's own `Sys/codehandler.bin` (Gecko OS's codehandleronly) at 0x80001800, its Wii MMIO patched as `GeckoCode.cpp` does, and its code-list address (`lis r15` / `ori r15` at +0x104 / +0x108, 0x80002338) changed to `codeliststart`. No Gecko OS or loader is bundled.
2. The `.gct` up to its end line (`F0000000 00000000`; GCTRealMate leaves code names after it) at `codeliststart`, refused if it does not fit before `codelistend`. A start inside Dolphin's handler (Gecko OS's default 0x800022A8, for its shorter handler) moves to Dolphin's own list address.
3. The pokes.
4. A branch to the handler (0x800018A8) in place of the `blr` that Gecko OS's hook of `hooktype` patches, found by **Gecko OS's byte patterns** (patchcode.c), not by addresses: any revision or region of a game. On Brawl NTSC-U Rev 1 and Rev 2 (same `main.dol` but one word, 0x8001BC9C): type 1 (VI) 0x801E9A2C, 7 (AXNextFrame, P+'s and REX's) 0x80200984, 2 0x80227E50, 4 0x801F0A2C, 5 0x801F0588, 6 0x801E1878; type 3's pattern is not in Brawl. A type not found falls back to the VI hook.
5. The handler runs once before the game's first instruction (PC at its entry, LR at the game's), as the loaders do.

**SDHC.** Brawl asks for IOS 36, and Dolphin gives a card over 2 GB only to an IOS with SDv2 (48, 56-62, 70, 80): on IOS 36 the game's driver says "SD card type is not memory" and every SD read fails, the mod's SDHC code or not. Mod launchers never really reload IOS 36: they stay on the homebrew IOS and write the game's IOS into 0x80003140 as `36, 0xFFFF` (measured after P+'s launcher; a real IOS 36 boot reads `36, 3608`). That is the only reason REX's and Cobalt's big cards ever worked: REX's card without its launcher crashes on IOS 36 and boots on IOS 58. So with card codes and a game IOS without SDv2, `Boot_BS2Emu` boots IOS 58 and writes `<game IOS>, 0xFFFF` as the launchers do (`OverrideBootIOS` still wins).

**Dolphin's own codes.** With the card's handler installed, `Gecko::RunCodeHandler` does not install its own or run it at VI (the card's hook runs it); its active codes (a room's) are written after the card's codes instead (`CardCodes::AppendCodes`), with five more icache flushes (`MAGIC_GAMEID`).

**Rooms.** The codes are in the game's RAM, so a joiner gets them with the machine; lobby starters have the same build hash and card root, so the same codes. Every machine of the build boots with the same `-C`.

## 4. Launcher

- `card_codes.ts` (the same rules as `tools/sdcard/card_codes.py`): `findCardCodesets`, `extractCardCodes`, `activeCardCodes` (no launcher, a card, a pick).
- `ModBuild.cardCodes`: the pick (`null`: none on the card; absent: not looked yet, looked for when the game is hashed). Its key (`<gct>|<config>`) is `parts.codes` and a `codes:` line of the build hash, only when there is one, so every other build keeps its hash; a new pick recombines the hash without reading the disc again (`withCardCodes`).
- `manager.ts` copies the codeset out of the card at each start; `mods_args.ts` passes the two `-C`s, never with a launcher.
- Add a game: `CardCodesLine` under the SD card field; `mods_cardCodesets` (the disc's game ID, then the card).

### 4.1 The catalog

- **The entry:** no `launcher`, and `cardCodes: { gct, config }` (paths in the card, absolute, no `..`). Launchers from before this leave such a game out (they need a launcher). Our store's pack is its only download: `sources` are not read for it, since the makers' card still has the homebrew ours does not.
- **Publish:** `games.py publish ... --card <sd.raw>` without `--launcher` finds the card's codesets (`--codes N`, default the first), copies the card, takes `/apps` and a root `boot.elf` / `boot.dol` off it (Gecko OS, USB Loader GX, a launcher's own `boot.elf`) with their clusters zeroed (`card_codes.py strip_homebrew`), packs and roots that copy, and refuses to publish without `--sync-tested "<the run>"`, which it keeps as the release's `sync-test.txt`. `source` and `mirror` refuse a game without a launcher; `fetch --no-launcher` takes the card alone.
- **The launcher:** `games.ts` installs the card alone (no launcher file, `installed.json` `launcherName: null` and the codes); the installed game becomes a build with `launcherPath: null` and the catalog's `cardCodes`; `game_items.ts` knows its rooms by the card's root, and its search hash is the disc, no launcher, a card and the codes (`cardCodesPart` in `build_hash_text.ts`, shared with the main process). A player's own copy is taken as the game only when it is the stripped card (its root), so in practice never.

## 5. Checked

- `harness/tests/test_card_codes.py` (cards not in the repo, skipped when absent): the Universe card (Gecko OS layout) and REX Raturdays' card without its launcher boot from the plain Rev 1 disc with writes off; the game reads its IOS as `36, 0xFFFF`, the handler reads the card's list, no "not memory", 930 / 31 files read from the card by 900 frames; REX's at its character select (its netplay codes boot there), Universe's at its title. With a Gecko code on in Dolphin as well, the code runs after the card's (`rex-no-launcher-True`). Run with a build of this Dolphin (`PPHARNESS_DOLPHIN`).
- Two machines (`harness/tools/machine_pace.py --mode pair --sd <card> --cfg Dolphin.Core.CardCodes=... --cfg ...Config=... --rtt 60 --synctest 6`, random inputs): REX's card without its launcher 6,816 frames, 0 desyncs, 58.8 fps mean, `NETBOOST.GCT` read by its codes; Universe 4,810 frames, 0 desyncs, 55.1 fps mean (59.6 median), about 1,360 files read from the card on each machine.
- Launcher: `card_codes.test.ts`, `mods_args.test.ts`, `add_build_dialog.test.tsx`; `src/dolphin/mods`, `src/dolphin/games` and the home page's tests pass.
- Catalog, end to end: `games.py publish` of the Universe card (no launcher) into a scratch store: `/APPS` (11.1 MB) and `/boot.elf` (0.5 MB) taken off, 8.59 GB packed to 5.85 GB in 34 s; `games.store.e2e.test.ts` against it over `games.py serve` installed it in 85 s with the catalog's card root; `test_card_codes.py` on that installed card: 930 files read, its title. Unit: `games.test.ts` (a card-only entry read, bad ones left out; installed without a launcher file), `mods_manager.test.ts` (the build has the catalog's codes, in its hash).

## 6. Not done

- No card-only game is in the real catalog yet: publishing one is Sarah's call (which mod, its picture, its sync test on the release).
- Other games' cards (decision 6).
- Rev 2 and PAL/Japanese Brawl were checked by the hook patterns only, not booted.
