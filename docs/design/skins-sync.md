# Skins online: the opponent sees a player's skin

Board card 2202, branch `skins-sync` (2026-12-20). The other half of the card, the player's own skin
library and the Skins page, is branch `skins-library`; the seam between them is §9. Background:
`research/09-skins.md` §5.2, §10-12 (local, not in git) and `docs/design/skins.md` (the preview).

A player has a few skins installed (costume files for a fighter, each standing in for one stock CSS
slot, its *base slot*). When they play one online, every machine of the match loads that file for
their port, fetched from our server; when it can't, every machine plays the base slot. Nothing waits
for a skin, and nothing desyncs because of one.

## 1. Decisions

| Question | Decision |
|---|---|
| When is a skin fetched | At **match found**: the opponent's shared skins for the match's build (at most 5) start downloading at once, smallest first, the one their lock-in names moved to the front when it is heard. Cached skins are used straight away. |
| When is it decided | The session's host decides it **with the game's setup** (`MaybeDecideSetup`), per port: the skin plays only if every other machine said it has the file, checked, before that moment. The setup is what every machine plays, so all load the skin or all load the base slot. Never waited for. |
| Size limit | Stored file at most **1,096,170 bytes** (P+'s largest stock costume, `FitSamus27.pac`, which `test_online_big_costumes.py` loads online through the Network heap). Unpacked at most **1,669,440 bytes** (largest stock, `FitPikmin21.pac`) and at most the largest stock costume of **that fighter** on the card (the fighter resource heap, §4). |
| Skins per account | **5** shared at once (server). More can be installed locally; only 5 are offered to opponents. |
| Download cache | `<userData>/skins/downloaded`, **100 MB**, oldest **last use** out (LRU). About 150-200 skins at the measured median. |
| Setting | Settings > Game: **Show other players' skins**, on by default. Off: nothing is fetched, this machine never says it has a skin, so every opponent plays their base slot here (and on their own machine too, §3). |
| Fallback | Always the skin's **base slot**, the stock costume it stands in for, which is what the lock-in's costume byte already carries (never costume 0). |
| Dittos | Unchanged rule of 2026-12-11 (95cd34658, 4b9a32e56): nobody's costume is changed; repeats are shaded. Two ports clash when their fighter, costume and skin (or none) are all the same, so a skin that falls back to the same base slot as the other player's pick is shaded like any repeat, and a shown skin never clashes with a plain costume. |
| Bones | A skin must have **exactly the stock skeleton** of its base slot's costume on that build (bone names, parents, flags, rest transforms), in every mode, not only Ranked. Hitboxes and hurtboxes hang off bones, so a fallback (a machine, a replay or a spectator without the file) then plays the same game. |
| Security, one line | A stranger can only make your game load a costume file that our server checked and stores, that your launcher checked again against your own card (size, structure, the same skeleton as the stock costume it stands in for), and that every machine agreed on; anything else, or the switch off, and you see their normal costume. |

## 2. The timeline (why match found, and why the host decides at setup)

Measured in a player's log (bug report 225, Unranked, P+ 3.2.1, 139 ms connect):

| t (s) | what |
|---|---|
| 0.000 | mm's match found reaches the game (`[Matchmaking] Match ID`) |
| 0.68 | connected to the opponent |
| 0.74 | the opponent's lock-in heard (made before the search: Unranked and Ranked lock in on the waiting room's CSS) |
| 0.79 | **game 1 setup** (Unranked's stage is random, so the host sets up as soon as both lock-ins are in) |
| 1.45 | own costume read (`FitKnuckles24.pac`) |
| 2.05 | **the opponent's costume read** (`FitIke06.pac`) |

- A fetch started when the lock-in is heard has about 50 ms before Unranked's setup: useless for game
  1. Match found is the earliest moment the opponent is known, about 0.8 s before the setup.
- Ranked game 1 strikes stages first (seconds), Direct and rooms pick a stage (seconds), and every
  game after the first of a session has the whole previous game. Those always have the skin.
- So game 1 of Unranked against a new opponent shows the skin only when it arrives in about 0.8 s
  (cached, or a fast line and a small skin): measured costume sizes (P+ 3.2.1 card, 750 files) are
  median 467,709 bytes, 90th percentile 699,168, largest 1,096,170. At 10 Mbit/s the median takes
  0.37 s, the largest 0.88 s, plus a round trip.
- Waiting for the skin instead (holding the setup up to a second when a fetch runs) would show it
  more often in game 1. Not done: a match must not wait for a skin (question for the card, §12).
- Prefetching every shared skin of the opponent at match found costs at most 5 x 1.1 MB, typically
  under 2.5 MB, once per opponent (cached after).

## 3. The flow

```
 owner's launcher                 accounts                 mm                       peer's launcher
 enable skin ─ PUT /v1/skins/<sha> ─> checks, stores
             ─ PUT /v1/me/skins ───> shared list (<=5) ─ users.updated_at ─> MmUser.shared_skins
                                                         match found: players[].skins (this build)
                                         game (core) <──────────────┘                 │
                                         game-status.json `skins.want` ─────────────> fetch GET /v1/skins/<sha>
                                                                                       check, cache
                                         Online/skins.json `ready` <───────────────── write
 lock-in {costume = base slot, sk = sha} ──── peer ────> core: `skr` (ready list) in its state messages
 host's setup: port's skin = sha when every other machine's `skr` has it, else none
 SESSION per port: skin (or none) ──> plugin: that port's costume file from Dolphin (§5), else base slot
```

- **Owner side.** The launcher uploads each enabled library skin (§9) when it is enabled and again at
  start if the server lacks it (a HEAD-like `GET /v1/me/skins` compare), and sets the account's
  shared list. The match-time fetch is then a plain GET of a file the server already checked.
- **mm** passes, with each match's players, the skins of that player's shared list for the match's
  build that the server holds and has not taken down (`players[].skins`: sha256, size, fighter, base
  slot). That list is the allowlist: a lock-in may name only one of them, and the receiving launcher
  fetches only those.
- **Lock-in.** When the CSS slot a player locks in with is one of their library skins (the core asks
  the launcher's `Online/skins.json` `own` map: fighter + this machine's CSS slot -> sha256 + base
  slot), the lock-in carries the base slot as its costume and the skin's sha256 as `sk`. A peer
  without skins support ignores `sk` and plays the base slot.
- **Ready.** Each machine's state messages carry `skr`: the skins of the session's other players it
  has fetched and checked (at most 5 per player), from `Online/skins.json` `ready`. With the setting off
  it is always empty. The owner's machine always has its own skin.
- **Setup.** The host, deciding a game's setup, gives port P its lock-in's `sk` only when every other
  machine's `skr` holds it (the host's own included); otherwise none. The joiner takes the setup as it
  comes (it already said which files it has, and keeps them for the session: the cache never evicts a
  file named in the running session's `ready`).
- **Off switch on the owner's side too.** A player who turned the setting off still shows their own
  skin to opponents who have it; the switch only decides what *they* see and download. Since the
  setup is one for all machines, an opponent with the switch off makes the skin fall back on both
  machines. That is the price of never desyncing.

## 4. Size, heaps, and the checks

- The Network heap: Brawl copies a compressed costume into one block of the Network heap before
  inflating it (memory `project-network-heap-costumes`, bug #75). Since the plugin moved to its own
  MEM2 pool (plugin-every-build) the block left is larger than `FitSamus27.pac`, but the only size
  proven online is the stock maximum, so that is the cap. An uncompressed ARC skin counts with its
  whole size, so it may be at most as large.
- The fighter resource heap: each fighter slot has `0x553400` bytes (`Fighter1Resoruce`, OSREPORT
  heap dump: Knuckles costume 24 + his files use 4.64 MB of 5.33 MB). The costume's unpacked copy
  shares it with the fighter's moveset and motion files. A skin no larger unpacked than the largest
  stock costume of the same fighter fits wherever stock fits; the receiving launcher reads that maximum
  from its own card (each costume's 4-byte LZ header). The global 1,669,440 is the server's bound,
  since the server has no card.
- Checks (`server/crates/skin_check`, the same source in the server and in the launcher):
  1. sizes as above;
  2. LZ77 type 0x10 or 0x11 inflated with bounds (output exactly the header's size, input consumed);
  3. an ARC whose every entry lies inside the file; at least one entry is a BRRES;
  4. every BRRES: its root and resource groups inside it, every sub-file inside it, only the
     sub-file kinds a costume has (MDL0, TEX0, PLT0, CHR0, CLR0, SRT0, PAT0, VIS0, SHP0, SCN0);
  5. at least one MDL0 (a costume file may hold several: 1,571 in the card's 570 costumes), each
     version 9 with its sections inside it, every bone inside the MDL0, its name inside, parent
     links pointing at bones of the same model, no cycles, at most 512 bones;
  6. the skeleton (each bone's name, parent, flags, billboard mode, scale/rotation/translation and
     its two 3x4 matrices) gives a canonical byte string; the launcher compares it with the stock
     costume of the base slot on its card (the server stores its SHA-256 for the record).
- What the checks do not prove: that every field of every MDL0 section the game reads (materials,
  shaders, objects' display lists) is sane. A crafted file passing them can still break the game's
  drawing of that fighter on machines that load it. Mitigations: only our server's files are ever
  loaded, uploads are tied to accounts and rate limited, `POST /v1/skins/<sha>/report` and
  `pp-admin skins remove` take a file down for every later match within seconds (mm's account poll),
  and the setting turns it all off. A stricter tier (only skins an admin approved are passed by mm)
  is one column away (`skins.status`), not on.

## 5. Delivering the opponent's file to the game (designed, not built)

The card stays stock (b95ff57d1). The SD card overlay of the preview (`docs/design/skins.md` §3.3)
is applied at boot and the play card is written by the game during play (access dates), so a
runtime overlay of the play card is not safe. The plugin reads the bytes from Dolphin instead:

- P+'s Tag Based Costumes already make every machine load `Fit<Char>$<name in hex>.pac` for a slot
  whose tag record has that name, and fall back to the plain costume when the file is missing
  (docs/game-code.md "Every player's tag costume"). A skinned port gets a lent tag record whose name
  is a reserved marker (`U+E000` then the port), so P+'s loader asks for a path no card has.
- The plugin hooks that open (`0x803EBEB8`, P+'s tag path open) and the read that follows for the
  marker path: it allocates the block P+ would (the size comes from SESSION's per-port skin size),
  puts `{port, address, size}` in a new PPOM block field, and Dolphin's GameBridge (frame end, the
  CPU thread) copies the checked file into it, compares its SHA-256 once more, and marks it done; the
  read completes on the next frame. A port without its bytes by then (never expected: the file was
  on disk before the setup) gets P+'s fallback, the plain costume. That is a desync risk only if one
  machine fails, so Dolphin treats a missing file named in the setup as a desync-recovery restart
  of the game without skins.
- SESSION grows a per-port `skin` (size + first 8 bytes of the sha256; PPOM version bump), and the
  replay's SESSION records it, so a replay plays the same file (§6).
- EmissaryRecomp: the same PPOM field; the recomp's file layer serves the marker path from the
  launcher's file directly (it reads the card through its own VFS).
- Builds other than P+: BrawlEx builds (Cobalt, REX, Raturdays) have no Masquerade list but the
  same tag costume path; vBrawl has neither (fixed slots, would need its own open hook). Each build's
  skeletons are checked against its own card (§12 of the research: Pikachu, Game & Watch and others
  differ between builds), so a skin is shared per build (`account_skins.game`).

## 6. Replays and spectators

- The replay records each port's skin (SESSION) and the match's keyframes were taken with that file
  in memory. Playing it back without the same bytes would restore keyframes whose pointers lead into
  another file, so playback needs the file: the launcher fetches it by hash (`GET /v1/skins/<sha>`,
  cached like any other) before it starts the playback Dolphin.
- A file the server no longer has (taken down) or that fails the checks: the replay plays the base
  slot from its start and seeking is off for that replay (keyframes not restored). The game is the
  same (same skeleton), the picture differs.
- Spectators get the setup with the skins and fetch the same way before the stream's first game
  starts on their machine; a spectator without the file in time watches with the base slot and joins
  only at a game's start (no keyframe).

## 7. Server (built)

- `migrations/0066_skins.sql`: `skins` (the files, by sha256, with sizes, skeleton hash, uploader,
  `status` ok/removed and why), `account_skins` (each account's shared list: sha256, build, fighter,
  base slot; at most 5), `skin_reports`. pp_mm may read `account_skins` and `skins (sha256, size,
  status)`; it reads them inside `common::db`'s account lookup (`MmUser::shared_skins`).
- accounts (`skins.rs`):
  - `PUT /v1/skins/{sha256}` (logged in with a connect code; body at most the stored cap + 64 KiB,
    413 past it): the bytes must hash to the key and pass `skin_check` (400 `bad_skin` with the
    reason); stored once (201), already there (200), taken down (410). Rate limit per account: 10 an
    hour, 20 a day; all skins together at most 2 GiB (507 past it).
  - `GET /v1/skins/{sha256}` (logged in): the file (immutable, `cache-control: private, max-age=1y`),
    404 unknown, 410 taken down. Rate limit 300 an hour, 1,500 a day (a busy evening is a few dozen).
  - `GET /v1/me/skins`, `PUT /v1/me/skins` `{skins: [{sha256, game, fighter, baseSlot}]}` (at most
    5, each a stored file not taken down); bumps `users.updated_at` so mm has it within 3 s.
  - `POST /v1/skins/{sha256}/report` `{reason}` (logged in, one per account per skin).
- mm: `players[].skins` in every match found (queue, rooms, Direct), only the match build's.
- `pp-admin skins remove <sha256> [--reason]`, `pp-admin skins restore <sha256>`, `pp-admin skins
  reports`.
- nginx: `location ~ "^/v1/skins/[0-9a-f]{64}$"` with `client_max_body_size 2m` in the repo's sarahvps2 file (prod's
  64k cap would refuse uploads; installing it on prod is a deploy step, not done).
- Disk: a skin is at most 1.1 MB, 5 shared per account; 2 GiB holds about 4,500 at the median
  (467,709 bytes stored). The nightly backup leaves out the skins tables' rows (`pp-backup.sh`):
  the files are players' own and re-uploaded by their launchers; a lost table costs one upload each.

## 8. Launcher (built: the Rust pieces)

`crates/skins/src/sync/`:
- `mod.rs`: the protocol types (`SharedSkin`, a stand-in `LibrarySkin`), `SkinSource` (the library
  seam, stubbed by `NoLibrary`), `SkinServer` (the accounts calls; the app wires
  `AccountsHttpClient::{upload_skin, skin, my_skins, set_my_skins, report_skin}` to it).
- `check.rs`: the receiver's checks: size and SHA-256 as listed, `skin_check` within the card's
  largest stock costume of that fighter, and the base slot's skeleton (`CardStock` reads Masquerade's
  list and the costume files through `Fat32Volume`, once each).
- `cache.rs`: the download cache (100 MB, LRU by last use, `index.json`, files named by sha256,
  pinned while a session names them).
- `fetch.rs`: `SkinFetcher`: `start_session(want, show)`, `lock_in_heard(sha)`, `run()` -> ready
  files; smallest first, the lock-in's first; cached files re-hashed and re-checked, new ones checked
  before they are cached; refused, unknown or taken-down files not asked again that session, a
  network failure retried by the next `run`; at most 2 at once; nothing with the setting off.
- `decide.rs`: the setup rule (§3) and the clash rule (§1) as pure functions, mirrored by the core.
- `upload.rs`: `to_share` (enabled, passes the checks, 5 newest) and `sync_shared` (uploads what the
  server's list lacks, then sets the list; other builds' entries kept after this build's, 5 in all;
  a file the server refuses is left out).
- `online_files.rs`: `Online/skins.json` (launcher -> game: `show`; `own`, every enabled library
  skin with this machine's slot and file number, so any extra slot becomes its base slot in the
  lock-in; `ready`, the checked files with size and path) and reading `game-status.json` `skins`
  (game -> launcher: `session`, `want`, `first`).
- Setting `showOthersSkins` (default true) in the settings crate; not yet in `src/settings/types.ts`
  and no row on the Settings page.
- The wire's `fighter` is Masquerade's cosmetic id (the library's `fighter`);
  `costume_slots::kind_for_cosmetic` gives the gmCharacterKind for the card's paths.

## 9. The seam with the library (branch skins-library)

`Library::enabled(build)` and `Library::skin_for_slot(build, fighter, css_slot)` (CONTRACT.md).
SYNC's `SkinSource` trait has the same two methods; after the merge `Library` implements it. What
goes over the wire is `{fighter, baseSlot, sha256}`, never the local extra slot.

## 10. Not built yet

- The core (Dolphin): `sk` in the lock-in, `skr` in state messages, the host's rule, SESSION's
  per-port skin, `game-status.json` `skins.want`, reading `Online/skins.json`.
- The plugin's marker-path read and Dolphin's copy (§5); the clash rule's skin term in the plugin.
- The launcher's wiring of `SkinFetcher` to the running Dolphin (the service loop), the upload on
  enable, the Settings row, replays/spectators fetching (§6).
- Portraits and stock icons of a shown skin (the in-match model only for now), and companions
  (Kirby's hats, Zelda/Sheik, Nana): only the one Fit file is sent; the companions stay stock on the
  other machines.
- Until the core and plugin side lands, the library's Play overlay (extra CSS slots at file numbers
  50+) must stay off online: an opponent has no file at that number.

## 11. Tests

- `cargo test -p skin_check` (server workspace): LZ inflate bounds, ARC/BRRES/MDL0 refusals, skeleton
  bytes; an ignored test over every costume extracted from a real card (`SKIN_CHECK_DIR=<folder>`).
- `cargo test -p e2e --test skins`: upload, dedupe, refusals, limits, shared list, report, mm's
  match found carrying the skins; `mm_grants.rs` covers pp_mm reading them; `cargo test -p admin
  --test skins_remove`: takedown, restore, reports.
- `cargo test -p ppo-skins sync`: cache eviction and pinning, fetch order and refusals, the setup and
  clash rules, the files' formats.

## 12. Open questions for the card

- Unranked game 1 against a new opponent shows the skin only if it arrives in about 0.8 s. Holding
  the setup up to a second when a fetch is running would show it more often, at the cost of that
  wait. Wanted?
- Should mm pass only admin-approved skins (curated) instead of every skin that passes the checks?
- 5 shared skins per account and a 100 MB cache: fine?
