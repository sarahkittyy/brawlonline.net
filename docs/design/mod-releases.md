# Older releases of catalog mods: cards as files, kept releases, shared ladders

Board card "Replays of older mod releases: keep old catalog releases + shared ladders" (from the card 1294 review,
`games-review.md` section 6), 2026-12-07. Sarah, on the first proposal: "could we diff by files on the sd card or
something, rather than blocks in a specific order? i also have a cloudflare bucket now", then "go ahead".

## 1. Why: card.index shares nothing between releases

`card.index` (`play-anything.md` 6.2) cuts a card into 64 KiB chunks from its first byte. A mod's next release is
a card made again, and its files start elsewhere, so no chunk lines up:

| Raturdays 1.1.1 -> 1.2.0 BETA | new bytes |
|---|---|
| card.index chunks (64 KiB from byte 0) | 0 of 76,788 chunks shared: the whole 3.99 GB pack |
| cluster-aligned blocks | 69% shared (but most mods' cards have 2 KiB clusters: too small to list) |
| **whole files** | 9,377 of 10,461 files the same; 1.38 GB packed (mostly new music) |
| 64 KiB pieces inside files | 60 MB less than whole files: not worth it |

So every update so far downloaded the whole card, and the store had no way to keep a release cheaply.

## 2. card.files (built)

`tools/games/games.py` writes, per release, `card.files` beside `card.index`. The launcher reads it in
`launcher/src/dolphin/games/card_files.ts`.

- **Pieces:** each file of the card in 1 MiB pieces from the file's own first byte, wherever the file sits
  (fragmented files are several runs). Whatever no file holds (FAT, folders, free space, the slack after a file's
  last byte) is cut along the card's 64 KiB boundaries. A piece is named by its hash (SHA-256, first 16 bytes) and
  lists every place on the card it goes. The places cover the card exactly once (the launcher checks), so a card made
  from it is byte for byte the release's (its root, `DolphinTool sdhash`, is the same).
- **Packs:** a release's folder packs only the pieces no earlier release of the game has (`files.pack.NNN`, a piece
  never split between two). The catalog's `card.packs` lists every pack the release's pieces are in, its own and
  older releases'.
- **Making a card:** into `sd.raw.next` beside the card the player has (which stays whole until the new one is),
  then renamed over it. Pieces already right in `sd.raw.next` are kept (a download that stopped), pieces the cards
  here have are copied (the release before, the player's own copy, kept releases; read by walking their FAT, so
  moved files are found), the rest fetched: from our packs, or from a makers' plain card file (`source` kind `card`)
  by the piece's runs. Zip sources and launchers from before card.files still use card.index.
- **Measured (2026-12-07, test store E:\brawl-online-testing\mod-releases):** 1.1.1 publishes 3.49 GB of pieces;
  1.2.0 BETA adds 1.36 GB. A first install from card.files is 4.24 GB (card.index: 3.99 GB).

## 3. Every release is kept (built)

- **Catalog:** publishing a new release moves the one it replaces into the game's `releases` (newest first), with
  its card.files (made then from its pack if it had none), and deletes that release's card.index pack (only
  launchers from before card.files read it, and they only get the newest). `games.py files --id <game>` gives the
  newest release a card.files without publishing again; `check` rebuilds every release from its pieces.
- **Launcher:** `Games.installRelease(id, release)` gets an older release into
  `<games>/<id>/releases/<release>/` (launcher file + `sd.raw`), its pieces copied from the game's own card where they
  are the same. `releases()` lists them; a replay of that build plays on it (`DolphinManager._findPlusFamilyCard`).
- **Replays:** mm's games table keeps the older release's entry with `"retired": true` and `"catalogRelease"`
  (the catalog's release name). A replay of it without the files offers "Download and play" (card 1298's dialog),
  which now gets that release instead of the newest.
- **mm:** a retired entry plays nothing: `hello`/tickets with its key are an unknown build's, `modes` none. It may
  share its codes with the release after it (a release that changed only card files).

## 4. Shared ladders (built)

A new release is a new id in mm's table. With `"ladder": "<older id>"` its Ranked sets rate the older release's
ratings: mm reads a player's rating by the ladder, writes it into `mm_matches.ladder` (migration 0059), and accounts
rates `ratings.game` / `rating_events.game` by it. The launcher asks for the leaderboard and profile with the
ladder's id. Without `ladder`, the release is its own ladder, as before.

## 5. A new release of a catalog mod, step by step

1. `games.py publish --store <store> --id <game> --release <new> ...` (the old release goes to `releases`).
2. In `server/config/games.json`: the old entry gets `"retired": true` and `"catalogRelease": "<old>"`; the new entry
   (new id, its codes) gets `"ladder": "<old id>"` (or the old entry's own `ladder`).
3. Upload the store's new files (the new release's folder; the old release's card.files and packs stay where they are).

## 6. Not done

- **The card root in a replay's INFO** (proposal step 4). A replay names its build by boot file + codesets only. Two
  releases with the same codes (a release that changed only card files) are one key: such a replay maps to the
  first matching entry of games.json, the newest. Recording `cardRoot` needs a core change (Config + ReplayRecorder)
  and the launcher passing the catalog's root.
- **Hosting:** the R2 bucket (`brawlonline`, cdn.brawlonline.net) mirrors prod's disk through pp-cdn-sync, which
  deletes objects that left prod. Old releases' packs kept only in R2 need a prefix pp-cdn-sync leaves alone;
  nothing is published yet.
- **Size shown before an older release's download:** the replay dialog's "Download and play" has no size (the
  catalog has `card.download`; a string is not added without review).
