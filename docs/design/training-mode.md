# Training Mode (P+TMM) behind the lab button

Status: built 2026-12-18 on branch `pptmm`, for the patch after the next one. It replaces Project Punch.

[Project+ Training Mode Mod](https://github.com/skierrz/pplus-training-mode) (P+TMM, GPL-3.0, by skierrz, who
gave his permission) is a Syriinge plugin for Project+ (`/Project+/pf/plugins/TrainingMode.rel`, one packed file
of a stub and eight modules). It has a boot menu of drills and scenarios, the Training Lab, and a Replay Vault that
plays Brawl Online's `.brep` replays with **takeover**: A takes a player over, D-Left retries from the same moment,
Start opens its menu, D-Pad Left/Right load and save a state during takeover. It is offline only: it turns itself
off when the netplay codeset is in use.

## Decisions

| Question | Decision |
| --- | --- |
| Project Punch | Removed. The lab button, its popup and Settings > Add-ons are Training Mode now. A card an older launcher made for Project Punch stays where it is (`<netplay>/project-punch/sd.raw`) and becomes Training Mode's at its update: Project Punch's files are deleted from it (the old manifest lists them), Training Mode's written. |
| One button | Yes: the same lab button, popup and Add-ons card; only the pack behind them changed. |
| Version | Pinned. The games catalog's `training` names the build (below); without one, the launcher's own pin (P+TMM v1.0.1-pre4's SD card files from its GitHub release). A new build is a catalog change, no launcher release. |
| Takeover | P+TMM's, the only one. No takeover of our own in the playback Dolphin. |
| Practice in Training | A button on each Project+ replay (Matches & Replays rows, the Replays list) that boots Training Mode straight into that replay. |
| Online | None. Training Mode is an offline tool. |
| EmissaryRecomp | Plays it as it played Project Punch (`launchProjectPunch`). Takeover needed a recomp fix (below). |
| Music toggle | Respected: P+TMM never touches the music volume (0x90E60F34 stays 0 with Music off, in the menu and in a replay). |
| Our fork | `D:\code\pplus-training-mode`, branch `brawlonline` (auto-play). Sarah opens the PR upstream herself. |

## The card

As Project Punch's (`crates/project_punch`, the crate kept its name): a copy of P+'s plain card with the zip's
`Project+/` files written on it, booted with P+'s Offline Launcher, in `<netplay>/project-punch/`.

- **Boot.** P+TMM turns P+'s boot into Training itself (`stub/boot_target.cpp`, at `sqBoot::setNext`), and only
  where BootToCSS picks Versus; a held X or Y (Minus on a Wii Remote) keeps Versus. The BootToCSS patch Project
  Punch's cards had (default case = `sqTraining`) stopped that, so `patch_codesets` puts the Versus default back
  (`restore_boot_to_versus`).
- **Controllers.** The Gecko codes of bugs #613, #727 and #749 (`MENU_PAD_CODES`) stay: Training to the first port
  with a controller, any port pressing a button takes Training's character select, Wii pads 4-7 too.
- **Manifest.** `pack: "tmm"`. A manifest without it is Project Punch's: never up to date, and Play refuses it
  ("replaces Project Punch. Update it first."), so the popup shows Update.

## The pinned build (catalog `training`)

```json
"training": { "version": "v1.0.1-bo1", "file": "training/TrainingMode-SD-card-files.zip", "size": 1011087, "sha256": "…" }
```

`file` (beside the catalog) or `url` (http or https, as the games' files; staging's store is http). Read with the catalog (`dolphin_games/src/catalog.rs`
`parse_catalog_training`, `Games::training`), also from the copy kept for when the site can't be reached. The
download must match `size` and `sha256`; a zip of at most 16 MiB. Set it with
`tools/games/games.py training --store <dir> --version <v> --zip <file>` (or `--url --size --sha256`, `--clear`).
Publishing the catalog is a production change.

Until our fork's build is hosted, the launcher's own pin is upstream's v1.0.1-pre4, which has no auto-play:
Practice in Training then writes the replay and boots Training Mode, and the replay is in its SD Replays list
(Replays, then Y).

## Practice in Training

`projectPunch_play { replay }`: `card_for_play(Some(path))` writes the `.brep` into `/Project+/replays/` (its own
file name, cleaned: `practice_name`) and its SD path into `/Project+/replays/autoplay.txt`, then the game boots. The
launcher keeps the last 20 replays it wrote there (`<folder>/practice.json`) and deletes older ones. The lab button
empties the request, so one a game never took does not play later.

Auto-play (fork commit 0708104b, `src/menu/autoplay.h`): with a request, the boot menu opens Replays as soon as the
character select runs; the Vault waits until Brawl's own Vault has been idle for 45 frames (earlier, its exit
fields are reset as it opens and the launch does nothing), opens SD Replays, finds the replay and plays it with
Takeover as the player set it. The Vault empties the file as it takes the request. The menu module's budget went
from 140 to 144 KiB (it had 544 B left; 217,664 B are free in OverlayMenu in scReplay).

Which replays: Project+'s own `.brep` files (not a mod's). P+TMM reads SETP sim versions 1..4 and checks the
replay's P+ build; a replay from another build says so in its list.

## EmissaryRecomp: hooks in the pad thread's loop

P+TMM keeps the player's own controllers during a replay with a hook at 0x8002BA84, right after the pad thread's
call of `updateLow`. That loop (0x8002B9C4) never returns, so its translation runs for good, and a patched function
only goes to the interpreter at its next entry: the hook never ran, A never reached the takeover. Recomp
`brawlonline/pptmm-padloop` 78de925: after that call, when the word at 0x8002BA84 is not the disc's, the loop goes on
in the interpreter from there (every register is in ctx after a call). Checked: auto-play, then a held A takes P1,
as in Dolphin. It needs an EmissaryRecomp release before this ships.

## Checked

- Dolphin and EmissaryRecomp (harness): a card with the request boots `scBoot -> scReplay -> scMelee` (sqReplay)
  with no input; A held takes P1 (`takeover active (P1 <- port 1)`).
- A whole replay at uncapped speed in Dolphin: no desync, the match ends normally.
- `ppo-project-punch` tests (22): fresh card, update, Project Punch card converted, Practice (write, request,
  pruning to 20, refusals), offline play, the launcher's own pin.

## Not done

- Hosting our fork's build and the catalog's `training` (production).
- An EmissaryRecomp release with 78de925.
- The launcher was not run end to end; the store, endpoint and page pieces are tested apart.
- Seeking in a replay is P+TMM's: keyframes every 3 s, back to the last one only, forward by fast-forward.
