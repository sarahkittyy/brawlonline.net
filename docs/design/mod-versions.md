# Mod Versions: the games and releases on this computer (board card, 2026-12-08: design only)

A page in Settings, below Add-ons, provisionally named "Mod Versions". It lists every game the launcher installed,
every release of each that is kept on this computer, and what each takes on disk. A release or a whole game can be
removed there. It also shows which older releases are here only for old replays, and how they got here. Settings >
Replays > Older Project+ Versions (`pplus-versions.md` 4) moves here.

Not built. Mockups: `run/design/mod-versions/` (the real Settings window and MUI parts; numbers made up), kit in
`kit/` (copy to `launcher/.scratch-mv`, `npx storybook dev -c .scratch-mv -p 6163 --ci --no-open`,
`bash shoot.sh m1-page=page`, `WIN_H=1130` for a tall shot).

| Shot | What |
|---|---|
| `m1-page.png`, `m1-page-tall.png` | a player with Project+ and four catalog mods (the tall shot shows the whole page) |
| `m2-downloading-tall.png` | an older vBrawl release downloading for a replay, with Cancel |
| `m3-pplus-only.png` | a Project+-only player: today's Older Project+ Versions, moved |
| `m4-remove-release.png` | Remove on an older release: the Games page's "Delete X?" Yes / No |
| `m5-delete-game.png` | Delete locally on a whole game: the same dialog, listing its releases |

## 1. What is on a player's disk today, and how it got there

| What | Where | How it came | Seen anywhere today? |
|---|---|---|---|
| A catalog game's newest release | `<games>/<id>/` (launcher file + `sd.raw`) | chip / + panel / Games page download | Games page (no size) |
| A catalog game's older release | `<games>/<id>/releases/<release>/` | a replay's "Download and play" (`with_replay_version.ts` `downloadReplayMod`, `mod-releases.md` 3) | nowhere |
| P+ older release's files | `<netplay>/pplus-versions/blobs/` | **automatically**: the P+ card update keeps the files it overwrites (`keepReplacedFiles`); or the replay dialog's download / "I have Project+ X on this PC" | Settings > Replays (size) |
| P+ older release's replay card (2 GB) | `<netplay>/pplus-versions/cards/<release>/` | **automatically** when a replay of that release is played and its files are here (no question asked then) | Settings > Replays (in the size) |
| A P+ card set aside | `<User>/Wii/sd (Project+ vX).raw` (2 GB each) | "This is not the correct P+ build" > Download (`setAsideProjectPlusCard`) | nowhere |

A catalog mod's update writes over its card (`sd.raw.next` renamed over `sd.raw`), so a mod's old release is never
kept by an update; it comes back only through a replay. P+ is the other way round: its update keeps the old files.

## 2. The page (m1)

- **Head:** the page's name and the launcher's "Total size: {0}" (Replays' string). On the right, an optional
  "Remove older versions (size)" button with the replay icon: removes every row marked "For replays" (one Yes / No first).
- **One card per game**, Project+ first, then the rest by size (biggest first, so the space goes where it shows).
  The card's head: the game's picture (the chips' art), its name, its total size, "Open game folder" (folder icon) and
  "Delete locally" (not on Project+, which the launcher needs). Project+'s card keeps today's sentence "These versions
  are kept to play replays from older versions, online play is always on Project+ {0}."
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
- **Project+'s set-aside cards** (`sd (Project+ v3.2.0).raw`) are rows of P+'s card: the file's name, the "SD card"
  tag, the existing line "Your {0} SD card is kept next to the new one.", size, Remove.

## 3. Removing

- **A release** (m4): the Games page's own "Delete {name}?" with No / Yes, its title the game and release, its body
  the release's size and replay count (data, no new words). Its replays stay; playing one asks to download it again.
- **A whole game** (m5): "Delete locally" gives the same dialog for the game, listing every release here. It is
  `Games.remove(id)` (the folder, older releases included; room saves stay, as now).
- Project+'s newest cannot be removed. A P+ older release's Remove is today's `removePPlusRelease` (files + card).
- Removing anything while that release's Dolphin runs (a replay playing on it, a game open) is disabled, with the
  existing "Close Dolphin to change this setting" as the tooltip.

## 4. What building it needs

- **Sizes:** main sums each folder (`<games>/<id>`, each `releases/<r>`, `pplus-versions/blobs` per release from its
  manifest, `cards/<r>`, the set-aside cards). `GamesService.sizes()` / `getPPlusVersions` grow a bytes field. A
  partial download counts as what is on disk.
- **How and when a release came:** today nothing records it. `installed.json` of a kept release gets
  `{ reason: "replay" | "update" | "download" | "import", at }`; `pplus-versions` keeps the same per release in a small
  `kept.json`, written by `keepReplacedFiles` ("update"), the replay dialog ("replay"), this page's Download, and the
  import. Releases from before the record have no line (only the "For replays" tag).
- **Removing a mod's release:** `GamesService.removeRelease(id, release)` (none exists: `remove(id)` deletes the
  whole game).
- **Replay counts:** a query over the replay index grouped by P+ release and by mod build -> catalog release.
- **Set-aside cards:** listed from `<User>/Wii/sd (Project+ *).raw`; removed with the file.
- **Moving the P+ section:** `PPlusVersionsSetting` leaves Settings > Replays; the replay dialog's "You can remove it in
  Settings > Replays." points here.

## 5. New text (for review)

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

Not drawn, would need words if wanted: a line for a release downloaded from this page or imported from the player's
own P+ folder (the mockups show those with the tag only).

## 6. Open questions

1. Placement: its own menu entry under Add-ons (drawn), or a section at the foot of the Add-ons page?
2. The name: the page also lists Project+ itself; "Mod Versions" or another name?
3. The "Remove older versions" button: wanted?
4. Games the player added themselves (Add game / Add mod folder): their files are theirs, and the Games page's
   Remove only takes them off the list. List them here with their size (no delete), or leave them out (drawn: out)?
5. A catalog mod's update: keep the old release for its replays automatically, as P+'s update does (Raturdays: about
   4 GB each time), or overwrite it as today, so the old release only comes back when a replay asks for it? Drawn:
   as today.
6. P+'s 2 GB replay card is made without a question when the release's files are already here (kept by the update).
   With this page showing it, keep that, or ask first?
