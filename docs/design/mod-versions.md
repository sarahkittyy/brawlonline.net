# Mod Versions: the games and releases on this computer (board card, 2026-12-08)

A page in Settings, below Add-ons, provisionally named "Mod Versions". It lists every game the launcher installed,
every release of each that is kept on this computer, and what each takes on disk. A release or a whole game can be
removed there. It also shows which older releases are here only for old replays, and how they got here. Settings >
Replays > Older Project+ Versions (`pplus-versions.md` 4) moves here.

Built (section 4) after the mockups, with one change from them: one row per release (section 2). Code:
`launcher/src/renderer/pages/settings/mod_versions/`. Mockups: `run/design/mod-versions/` (the real Settings window
and MUI parts; numbers made up; drawn before the one-row change, so they show a separate set-aside card row), kit in
`kit/` (copy to `launcher/.scratch-mv`, `npx storybook dev -c .scratch-mv -p 6163 --ci --no-open`,
`bash shoot.sh m1-page=page`, `WIN_H=1130` for a tall shot).

| Shot | What |
|---|---|
| `m1-page.png`, `m1-page-tall.png` | a player with Project+ and four catalog mods (the tall shot shows the whole page) |
| `m2-downloading-tall.png` | an older vBrawl release downloading for a replay, with Cancel |
| `m3-pplus-only.png` | a Project+-only player: today's Older Project+ Versions, moved |
| `m4-remove-release.png` | Remove on an older release: the Games page's "Delete X?" Yes / No |
| `m5-delete-game.png` | Delete locally on a whole game: the same dialog, listing its releases |
| `built-0-with-aside-card.png` .. `built-3-remove-older.png` | the built page in a launcher build on staging profile a (Project+ with its kept v3.2.0, Cobalt X, REX Raturdays TE 1.1.1 with Update), a release's Remove, Remove older versions. built-0 and built-2 show a 13-byte test file named as a v3.1.5 card put aside, listed as its own row then; such cards are no longer listed |

## 1. What is on a player's disk today, and how it got there

| What | Where | How it came | Seen anywhere today? |
|---|---|---|---|
| A catalog game's newest release | `<games>/<id>/` (launcher file + `sd.raw`) | chip / + panel / Games page download | Games page (no size) |
| A catalog game's older release | `<games>/<id>/releases/<release>/` | a replay's "Download and play" (`with_replay_version.ts` `downloadReplayMod`, `mod-releases.md` 3) | nowhere |
| P+ older release's files | `<netplay>/pplus-versions/blobs/` | **automatically**: the P+ card update keeps the files it overwrites (`keepReplacedFiles`); or the replay dialog's download / "I have Project+ X on this PC" | Settings > Replays (size) |
| P+ older release's replay card (2 GB) | `<netplay>/pplus-versions/cards/<release>/` | **automatically** when a replay of that release is played and its files are here (no question asked then) | Settings > Replays (in the size) |
| A P+ card set aside | `<User>/Wii/sd (Project+ vX).raw` (2 GB each; `(Project+ custom)`: codes of no release) | "This is not the correct P+ build" > Download (`setAsideProjectPlusCard`) | nowhere |

A catalog mod's update writes over its card (`sd.raw.next` renamed over `sd.raw`), so a mod's old release is never
kept by an update; it comes back only through a replay. P+ is the other way round: its update keeps the old files.

## 2. The page (m1)

- **Head:** the page's name and the launcher's "Total size: {0}" (Replays' string). On the right, an optional
  "Remove older versions (size)" button with the replay icon: removes every row marked "For replays" (one Yes / No first).
- **One card per game**, Project+ first, then the rest by size (biggest first, so the space goes where it shows).
  The card's head: the game's picture (the chips' art), its name, its total size, "Open game folder" (folder icon) and
  "Delete locally" (not on Project+: its own release has Remove on its row, section 3). Project+'s card keeps today's
  sentence "These versions are kept to play replays from older versions, online play is always on Project+ {0}." Its
  size is left out when nothing of it is here (the size string's least is "1 MB"). Since the Settings review
  (2026-12-11) the head's button says "Remove all" (one verb with its rows' Remove; the dialog is the same) and the
  sentence is two: "...from older versions. Online play is always on Project+ {0}."
- **One row per release**, under its game:
  - the release's name (P+: "Project+ {0}"; a mod: the catalog's release name);
  - tags: "Latest" for the newest; "Installed" for an older newest-on-this-PC with "Update (size)" beside it; **"For
    replays"** (amber, replay icon) on every older release kept for replays;
  - the replay icon and how many of the player's replays are from that release (from the replay index;
    `game.pplus_release`, and a mod replay's build mapped to its catalog release by `buildCatalogRelease`). A 0 says
    it is safe to remove;
  - under a "For replays" row, how and when it came, so a download the player forgot about is explained:
    "Kept when Project+ updated to v3.2.1 · Oct 20, 2026" (automatic) or "Downloaded to play a replay · Dec 3, 2026";
  - its size, and Remove / Download / Update / a running download's bar ("Downloading {done} / {total}") and Cancel.
- **Older releases not on this computer** are listed only when the player has replays of them (P+ as today:
  "Not downloaded" + Download; a mod the same). A catalog release nobody here played is not listed.
- **One row per release, whatever it is made of.** A Project+ release's kept files, its replay card and a card of it
  put aside (`sd (Project+ v3.2.0).raw`) are one row: its size is theirs together and its Remove deletes them all. A
  card put aside on a release the store keeps gives that release its files (`pplusVersionStates`, once a run, and
  before a download: only what it lacks is fetched). The card shows only in the row's size and in Remove's dialog
  (its path, since Remove deletes it): no line or row of its own, which read as a version of its own. A card put
  aside on a release Brawl Online has no files for is not listed (it is no version for replays). The card put aside is not
  used as the replay card: the replay card is made again from the player's own card whenever that card or the plugin
  changes, so both stay until the release is removed.

## 3. Removing

- **A release** (m4): the Games page's own "Delete {name}?" with No / Yes, its title the game and release, its body
  the release's size, replay count and the paths of the cards put aside that go with it (data, no new words). Its
  replays stay; playing one asks to download it again.
- **A whole game** (m5): "Delete locally" gives the same dialog for the game, listing every release here. It is
  `Games.remove(id)` (the folder, older releases included; room saves stay, as now).
- **Project+'s own release** (board card, 2026-12-08: a player who wants Brawl Online for another game asked how to
  delete P+, which start-up downloads unasked): Remove on its row too, the same dialog. It is `removeProjectPlus`
  (section 7). Removed, the row says "Not downloaded" with Download (`getProjectPlus`, its progress on the Play
  button as at start-up). "Remove older versions" never takes it.
- A P+ older release's Remove is `removePPlusRelease` (files, replay card, cards
  put aside); a replay Dolphin playing on it is closed first, as before. A mod's older release plays from a copy of
  its card (`_preparePlusFamilySdCard`), so nothing of it is open while it plays.
- **Remove older versions** asks with the launcher's ConfirmationModal, listing every older release here.

## 4. How it is built

- **Sizes:** `on_disk` (dolphin_games/src/games.rs): each game's folder without `releases/`, the player's own copy's two
  files for an `own` game, each kept release's folder. Project+: `getPPlusVersions` gives `currentCardBytes` (the
  player's card) and `asideCards`; an older release's size is its files no other kept release needs plus its replay
  card (as before) plus its cards put aside. A download that did not finish counts as what is on disk, with Download
  to carry it on.
- **How and when a release came:** a kept mod release's `installed.json` has `reason` ("replay" from the replay dialog,
  "download" from this page) and `at`. `pplus-versions/kept.json` has `{ reason, at, to? }` per release: "update"
  from `keepReplacedFiles` (the card update now says from and to), "replay" / "download" from `preparePPlusRelease`
  (`ensureReplayRelease`'s new `reason`), "import" from a folder or a card put aside. The first way stays;
  removing the release forgets it. Only "update" and "replay" have a line; releases kept before this have the tag
  alone.
- **Removing a mod's release:** `GamesService.removeRelease(id, release)` (a download of it running stops first).
- **Replay counts:** `GameRepository.versionCounts` (game_build, pplus_release, count) over the whole replay index,
  mapped to Project+ releases (a replay without one counts as the launcher's) and to catalog releases with
  `gameOfBuild` + `buildCatalogRelease` (a games.json entry without `catalogRelease` is the catalog's newest).
- **A download running** shows on its own row (`GameJob.release` names an older release's), with Cancel.
- **Moved:** `PPlusVersionsSetting` left Settings > Replays (its strings are `ModVersionsMessages` now, unchanged); the
  replay dialog's disk line points to Settings > Mod Versions.

## 5. New text (for review)

(Removing Project+'s own release, section 7, adds none: it reuses Remove, "Delete {name}?", "Not downloaded" and
Download.)

Everything else on the mockups is an existing string (`ReplaySettingsMessages`, `ModsMessages`,
`AddonsSettingsMessages`, `ReplayBrowserMessages.totalSize`, `PPlusBuildDialogMessages.kept`).

| Where | Text |
|---|---|
| Settings menu + page name | Mod Versions (the card's provisional name) |
| Tag on an older release kept for replays | For replays |
| How it came (automatic) | Kept when {game} updated to {release} · {date} |
| How it came (replay dialog) | Downloaded to play a replay · {date} |
| Replay count's tooltip | {n} of your replays are from this version |
| Head button (optional) | Remove older versions ({size}) |
| Replay dialog's disk line (changed) | Disk: 2 GB for a copy of {0}'s SD card. You can remove it in Settings > Mod Versions. |

Not written, would need words if wanted: a line for a release downloaded from this page or imported from the player's
own P+ folder or a card put aside (those show the tag alone).

## 6. Open questions (built with the drawn answer until decided)

1. Placement: its own menu entry under Add-ons (built), or a section at the foot of the Add-ons page?
2. The name: the page also lists Project+ itself; "Mod Versions" or another name?
3. The "Remove older versions" button: wanted? (built)
4. Games the player added themselves (Add game / Add mod folder): their files are theirs, and the Games page's
   Remove only takes them off the list. List them here with their size (no delete), or leave them out (built: out)?
5. A catalog mod's update: keep the old release for its replays automatically, as P+'s update does (Raturdays: about
   4 GB each time), or overwrite it as today, so the old release only comes back when a replay asks for it? Built:
   as today.
6. P+'s 2 GB replay card is made without a question when the release's files are already here (kept by the update).
   With this page showing it, keep that, or ask first? Built: as today.

## 7. Removing Project+ itself

Start-up gets Project+'s release whatever game the player came for (the 2 GB card from P+'s official zip). Removing it
makes Project+ one more game that is here or not:

- **What goes:** the player's card `<User>/Wii/sd.raw` (with what the game wrote to it: P+'s settings and its own
  replays on the card), the copy Play boots `pponline-sd/` (another 2 GB, the plugin on it), and EmissaryRecomp's
  hard links to that copy (`<recomp>/UserData/sd.raw`, `playback/UserData/sd.raw`, only when they are the same file:
  a mod's card linked there stays). The row's size is the card plus that copy.
- **What stays:** what the other games need of P+'s release (its two launcher DOLs, the Brawl save template and the
  marker, about 17 MB: `pplus_boot_files.rs`), the older releases kept for replays (their own rows), the mods.
- **The launcher's look keeps its P+ part.** The look is extracted from the player's disc and P+'s card
  (`brawl_assets/src/extract.rs`); the card gives the teal background and its grid, the stock icons of P+'s own
  characters, the stage select and ITEM SWITCH icons, and replaces most of the rest. Before the card goes,
  `keep_sd_files` runs the extraction against the card with every file it reads recorded, and writes those files (6,
  about 15 MB on v3.2.1) as a card folder, `<userData>/game-assets/pplus-card/Project+/pf/...`, which `SdSource` reads
  as it reads the card. The look's sources are then the disc and that folder, and it extracts the same files (checked:
  every file and the manifest identical, brawl_assets' integration tests and a real launcher). With no disc set the sound
  effects' files are not found (their groups come from the disc's sound archive): those sounds would then be Brawl's.
  When the card comes back, the look is extracted from it again.
- **Start-up no longer gets it:** `<netplay>/pplus/removed.json` is written; while it is there, start-up (and
  switching games) gets only the mods' share of P+'s release, as for a player switched to a mod. Anything that plays
  Project+ gets the whole release again and deletes the file: Play on Project+ (in the game's own search too, which
  starts from Play), a P+ replay or spectated game, an older release's replay card (made from the player's card),
  Project Punch (it asks for Play first, as before), Mod Versions' Download. A mod's replay no longer gets P+'s card
  (only the mods' share, as a mod's Play).
- **Not while it plays:** with the netplay Dolphin or EmissaryRecomp open it says so (`netplay_open_message`); replays
  and spectated games on the card are closed first.
- Code: `DolphinManager::remove_project_plus` / `get_project_plus`, `ProjectPlusLook` (set at start-up,
  `app/src/install_modules.rs`), `pplus_release.rs` `mark_project_plus_removed`; tests: ppo-dolphin's
  `remove_project_plus`, brawl_assets' integration tests (kept files),
  `mod_versions_view.test.tsx`. Real launcher (2026-12-08): `built-4-pplus-here.png` .. `built-7-pplus-downloaded-again.png`
  (before the size fix: a removed Project+ read "1 MB").
