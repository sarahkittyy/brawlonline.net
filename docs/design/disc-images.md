# Disc images: any format, and Brawl Rev 1 with Rev 2 in Other Games rooms (design)

Status: implemented on 2026-10-21. The request (2026-10-21): accept RVZ and WBFS images (some players do better with Dolphin's conversion than with NKit), and let players of the same Brawl mod play together on different Brawl discs (REX on Rev 1 with REX on Rev 2, a WBFS or another format).

## 1. The problem

The launcher checked a Brawl disc by the MD5 of the whole file: only a full, uncompressed redump ISO passed. RVZ and WBFS were turned away by their extension (a rule from the upstream Slippi launcher, `3940f2ea`, 2024), and so was every image converted back to an ISO by Dolphin or NKit from a scrubbed source, though the game reads the same data from all of them. Other Games rooms named a disc by the SHA-1 of its contents, so an ISO and a WBFS of one disc, or Rev 1 and Rev 2, could not share a room.

## 2. A disc's game data

What the game reads is the disc's game partition. A Wii partition is hashed in a tree: each block's H0-H2 hashes, the H3 table over them, and the H3 table's hash in the partition's TMD. Once every block the game uses checks out against that tree, the game reads exactly what the TMD says, whatever file holds the disc.

`DolphinTool gamedata -i <image> [-p]` (`dolphin/Source/Core/DolphinTool/GameDataCommand.cpp`) runs Dolphin's `VolumeVerifier` over the image (any format Dolphin reads) and prints JSON: the game ID, revision, the game partition's offset, the TMD's SHA-1, whether the H3 table matches the TMD, and how many used and unused blocks fail their hashes (`VolumeVerifier::GetBlockErrors`, added for this). **`game_data`** is the SHA-1 of `"game-data-v1\n"`, the game ID, the partition's offset (8 bytes, big endian) and the TMD, and is null unless the H3 table checks out and no used block fails. The offset is part of it because it sets the emulated loading times: Dolphin's own verifier warns that a moved partition cannot play NetPlay with a good dump. The junk filling, the update partition and the image format are not part of it. A GameCube disc has no hashes: its `game_data` is null.

Measured with this PC's discs (2026-10-21):

| Image | `game_data` | Unused blocks failing |
|---|---|---|
| Brawl NTSC-U Rev 1, redump ISO (`D:\Roms\Wii\SSBB_NTSC2.iso`) | `0d79fc54…` | 0 |
| Rev 1, scrubbed RVZ (DolphinTool `--scrub`) | `0d79fc54…` | 8088 |
| Brawl NTSC-U Rev 2, redump ISO | `e6ae2404…` | 0 |
| Rev 2, RVZ (zstd 5, 128 KiB) | `e6ae2404…` | 0 |
| Rev 2, scrubbed ISO | `e6ae2404…` | 8088 |
| Rev 2, WBFS (2 MiB clusters, all-zero clusters left out, as USB loaders' tools write it) | `e6ae2404…` | 8088 |
| that WBFS missing one used cluster | null (64 used blocks fail) | 8088 |
| the scrubbed ISO with one byte of game data changed | null (1 used block fails) | 8088 |
| New Super Mario Bros. Wii (USA, Rev 2) | `87033344…` | 0 |
| Mario Kart Wii (USA) | `479693e6…` | 0 |

Reading a whole Brawl disc took 22 s from a cold file (the MD5 took ~25 s), 2-4 s from the OS cache. `-p` prints `progress <done> <total>` lines on stderr, so the launcher shows a bar for every format.

Not tested: NKit images (no NKit tool here). Whatever they are, the same rule decides: an NKit image whose game partition is where the disc has it and checks out is accepted; one that moved it is not.

**A real USB Loader GX WBFS** (bug report #110, 2026-10-22: DRSH#214's backup said "verification failed"). The WBFS above was made by a script, not by a loader. libwbfs, the library USB Loader GX and Wii Backup Manager write a WBFS with, copies only the disc's first partition group (`wiidisc.c` `do_disc`) and, with the default "game partition only", rewrites that group to list only the game partition. Brawl also has a second group: 12 channel-installer partitions (the Masterpieces, from 0x1DA550000), which the table still lists and the WBFS does not have. Dolphin's `DiscScrubber::ParseDisc` failed on the first of them and gave up the whole scrub, so `VolumeVerifier` had no scrubber and every block the WBFS left out counted as a used block failing: a perfect dump got `game_data` null. Now `ParseDisc` skips a partition other than the game partition that it cannot read (with the free table as it was before it), and still fails when the game partition cannot be read. Measured with USB Loader GX's own libwbfs (`source/libs/libwbfs`, built for the PC, "game partition only", 2 MiB sectors, trimmed, split at 4 GiB - 32 KiB into `.wbfs` + `.wbf1` as on a FAT32 drive) from the Rev 2 redump ISO:

| Image | Before | After |
|---|---|---|
| that WBFS, one file or split | null (8000 used blocks fail, 0 unused) | `e6ae2404…`, 8000 unused |
| the split WBFS with one byte of game data changed | null | null (1 used block fails), 8000 unused |
| the redump ISO / the scrubbed ISO | `e6ae2404…` | `e6ae2404…` (0 / 8088 unused) |

The Masterpieces are not part of `game_data`, so such a WBFS is accepted, and a player who opens Vault > Masterpieces in a room with it would desync. The launcher's verification cache is version 3 so that a WBFS rejected before is checked again (an image accepted under version 2 stays accepted), and Brawl Mods' `BUILD_HASH_VERSION` is v5 so its games are hashed again once (a WBFS game's disc becomes `BRAWL_NTSC_U_DISC`; until both players update, a room between an older launcher and a newer one with such a WBFS shows another disc). The reporter's WBFS failed 8041 blocks and their ISO (converted from a WBFS: 3795 x 2 MiB) 41 used blocks besides 8088 unused: about 41 blocks of their dump are damaged, as libwbfs writes the last buffer again where the disc does not read and goes on, so that backup is still refused.

**An image cut short** (bug report #975, 2026-12-22: "The Game Disc could not be read" when P+ or R+ starts). A plain image that ends early, as a download that stopped leaves it, was accepted: `VolumeVerifier` reads up to the end of the file, so the blocks after it were never checked and counted as no error, and the header, the TMD and the H3 table are all near the start. The first 700 MB of the Rev 2 redump gave `e6ae2404…` with 0 blocks failing, and the game stopped at its read of `0x351ae9d8`, as in the report. Now `GetBlockErrors` counts the blocks past the end too: used up to the end of the game partition's last file, unused after it, so an image without only what follows the game's files (the Masterpieces) is still accepted. Compressed images were not affected: they say the disc's size, and their missing data fails to read. The launcher's verification cache is version 4: an accepted plain image smaller than 8,511,160,320 bytes is checked again, and every other result of version 3 stays. `BUILD_HASH_VERSION` did not change, so an Other Games disc cut short and hashed before this keeps its hash until it is hashed again.

**A dump of only the first layer** (bug report #1120, 2026-12-27: a disc image that had worked was refused). The check above also refused plain images of exactly 4,699,979,776 bytes, a single-layer disc's size, which CleanRip writes when it is not set to dual layer. Such an image lacks 153 of Brawl's 5,314 files: 152 in `movie/` (Subspace Emissary's cutscenes, How to Play, the fighters' endings) and `dummy2.dat`, which is padding. Every other file ends before 4,278,059,008. `GetBlockErrors` now takes the end of the last file the game needs (`GetNeededEnd`: for `RSBE01`, not `movie/` nor `dummy2.dat`), so blocks missing after it count as unused and the image is accepted with the same `game_data` as a whole one; an image that ends earlier is still refused. Blocks that are there and fail their hash count as before, movies too, so a WBFS made from such a dump is still refused. The game stops with "The Game Disc could not be read" where it plays a missing movie. EmissaryRecomp does not read such an image in place (it refuses one that ends before the game partition does). The launcher's verification cache is version 5: a plain image smaller than the disc that version 4 refused is checked again.

## 3. P+ (Settings > Game, quick start)

`launcher/src-tauri/crates/main/src/verify_iso.rs`: a disc is accepted when its `game_data` is NTSC-U Brawl Rev 1's or Rev 2's (`BRAWL_NTSC_U_GAME_DATA`, `launcher/src-tauri/crates/dolphin_base/src/brawl_disc.rs`). A plain image whose header is another game is still refused at once, without reading 8 GB. If DolphinTool cannot run (missing, blocked by an antivirus), a plain image falls back to the old MD5 check; any other format is then refused ("DolphinTool is needed to read it"). The check runs with the bundled Dolphin's DolphinTool (`check_iso.rs` `iso_game_data_reader`, after `bundled_dolphin_ready`). The verification cache has a version now (`v: 2`): a result from before (an RVZ refused by its name, a scrubbed ISO by its MD5) is checked again.

The quick start's ISO step and Settings > Game take `.iso .rvz .wbfs .wia .gcz .ciso` (`DISC_IMAGE_EXTENSIONS`); 7z archives still get "7z files must be extracted to be used in Dolphin.".

P+ online play already ran Rev 1 against Rev 2 (its rollback covers the game's memory, not the disc ID). A WBFS or an RVZ gives the game the same bytes at the same offsets as the ISO, so nothing else changes for P+.

## 4. Other Games rooms

A build's disc part (`launcher/src-tauri/crates/dolphin_mods/src/disc_info.rs` `disc_identity`) is the disc's `game_data`, and NTSC-U Brawl Rev 1 and Rev 2 are one disc, `BRAWL_NTSC_U_DISC` (the SHA-1 of `"disc: NTSC-U Brawl, Rev 1 or Rev 2"`), labelled `RSBE01` in rooms. A GameCube disc, or a Wii disc whose game data does not check out, is still its contents' SHA-1. So a REX player on a Rev 1 ISO joins a REX room hosted on a Rev 2 WBFS, if the launcher (`.elf`/`.dol`) is the same and both or neither have an SD card (the card is synced as before). mm compares the disc part as before (`common::mods::join_mismatch`); only its message changed ("Make sure you both have the same version of the game.").

The build hash is v4 (`brawl-mods-build-v4`; `buildHashKey` `v4|`), so every game is hashed again once after the update: at the first start of a launcher with the new version (`ModsManager.rehashChanged`, one game at a time in the background, every game whose `hashKey` has another version; a join by code waits for it). The pass runs once per version (settings `modsHashVersion`): a game that fails it (an unplugged drive), or whose files change later, is hashed at its next Host or Join as before. Until 2026-10-22 that happened only when the game was hosted or joined, and the room list matched rooms by the stored v3 parts, so a player's REX showed every REX room as another disc (and the plain Brawl disc beside it as the one to fix, "add an SD card") until they removed the game and added it again. Two games that are now one disc (Brawl Rev 1 and Rev 2 of one mod) both stay; a new or edited game is still refused as a duplicate. A game's save store is named by its build hash (`<User>/Saves/<hash16>`, `Core/WiiRoot.cpp`): when a game's hash changes, its store moves to the new hash (`save_import.rs` `move_save_store`), unless the new hash has one already. Known disc names (`known_builds.rs`) are keyed by the new parts.

Players on a launcher from before this cannot share a room with players on this one: their disc parts differ (content SHA-1 against game data), and Dolphin's machine-session protocol is 3 now (below), so the session refuses the join too.

## 5. Rev 1 and Rev 2 in one machine session

The two discs have the same game files; `main.dol` differs in one word, the revision the game checks at boot. Booted in Dolphin (single core, the same fixed RTC, no input) to frame 1500 and diffed: two Rev 1 boots are byte for byte the same, and Rev 1 against Rev 2 differ in exactly 4 bytes of MEM1 and none of MEM2, every one the revision (1 or 2):

| Address | What |
|---|---|
| `0x80000007` | the disc ID's revision in low memory |
| `0x8001BC9F` | the operand of `main.dol`'s revision check |
| `0x8049493F` | the DVD library's copy of the disc ID |
| `0x804E4585` | the game's copy of the disc ID |

A whole-machine session checksums all of RAM, so those bytes made every check fail: 340 desyncs in ~9000 frames with the build before this. `RollbackManager::SetChecksumMasks` takes byte ranges the checksums read as zero (`ForChecksum`, in the change, slice, full and digest checksums); they still roll back, unlike excluded regions. `MachineSession` sets `BRAWL_DISC_REVISION` (the four bytes) for a Brawl session (`Boundary::BrawlLoop`) at its first boundary and clears it at `Stop`. The machine-session `PROTOCOL_VERSION` is 3, since the checksums changed. A late joiner loads the room's machine image, revision bytes included; its own disc only differs in the revision byte of its header and that word of `main.dol`, which the game does not read again.

Tested (2026-10-21, `harness/tools`):

| Run | Discs | Result |
|---|---|---|
| `machine_pace.py --mode pair --iso2`, random input, 90 s after a 60 s warm-up, build before this | Rev 1 ISO, Rev 2 ISO | 340 desyncs in 8981 frames |
| the same, this build | Rev 1 ISO, Rev 2 ISO | 0 desyncs in 8983 frames |
| `machine_desync.py --match --joiner-iso`, 60 ms RTT: a late join at the character select, then a match to its end | host Rev 2 WBFS, joiner Rev 1 scrubbed RVZ | 0 desyncs in 14546 frames (match 6116-13722), ~450 rollbacks each |
| `machine_desync.py --together --match`: both boot together, then a match to its end | Rev 1 ISO, Rev 2 WBFS | 0 desyncs in 11827 frames (match 3409-11085), 412 and 539 rollbacks |
| `machine_desync.py --together`, REX 0½ Hotfix 1's netplay launcher and SD card, random input | Rev 1 ISO, Rev 2 WBFS | 0 desyncs in 10455 frames |

Not run: macOS and Linux (`dolphin-tool gamedata` builds there with the rest of DolphinTool), the packaged launcher's quick start with an RVZ or a WBFS, a room through mm with real clients.

## 6. Wii WADs in Other Games

Added 2026-12-11 (GitHub PR #90 and the commit after it). Other Games takes a `.wad` beside disc images. DolphinTool's `header` reads a WAD (game ID from its TMD, `NABE01` for Mario Kart 64's Virtual Console release, its title ID, no internal name), and Dolphin boots one with `Boot_WiiWAD`. That installs the title into the NAND at boot: in a room, the session's temporary NAND (`WiiSession`, thrown away at the end, the save still from and to the build's own store); offline, the build's store, where it stays. `gamedata` refuses a WAD (it reads discs).

**A WAD's part in a build** (`launcher/src-tauri/crates/dolphin_mods/src/wad.rs`) is not the file's SHA-1. Two WADs of one title often differ as files (a console's own ticket or one made for the WAD, the certificate chain, the footer, a fakesigned TMD's padding), and none of that is what the machine runs. It is the SHA-1 of `"wad-contents-v1\n"` and the TMD's IOS, title ID, title type, group ID, access rights, title version, content count, boot index and content records (ID, index, type, size, SHA-1). Dolphin checks each content against its SHA-1 when it installs the WAD (`ESCore::ImportContentEnd`), so a WAD whose contents do not match its TMD does not boot, and two WADs with the same fields install the same bytes. Mario Kart 64 with its ticket and certificates changed: another file SHA-1, the same part.

**The machine image leaves the installed contents out** (`MachineSession.cpp` `IsInstalledContent`). An image carries the session NAND's `tmp`, `title` and `shared2`, and for a WAD `title/<id>/content/*.app` is the game itself: every player read it from disk at each join and the joiner got it. Every player installed the same contents at boot, so the running title's `.app` files are left out, and a joiner moves its own aside while `UnpackNand` replaces `title/`, then back (an image that has them, from an older Dolphin, wins). A disc's content folder holds only its `title.tmd`, so a disc game's image is unchanged. The launcher ships with its Dolphin, so a room of WADs is always between Dolphins that do this.

**Controller:** a Virtual Console WAD (title type 00010001, game ID starting C, E, F, J, L, M, N, P or Q) defaults to a GameCube controller (`types.ts` `isVirtualConsole`): a Wii Remote alone plays few of them. Other WADs (WiiWare) keep the Wii Remote.

Tested (2026-12-11, `machine_desync.py`, a late join at frame ~2120, 40 ms RTT, 40 s of random input), Mario Kart 64 (USA) Virtual Console WAD:

| Dolphin | Image for the joiner | Result |
|---|---|---|
| before | 11.8 MB (117.0 MB raw) | 0 desyncs to frame 4532 |
| this change | 10.8 MB (101.8 MB raw); the joiner kept its 4 installed contents | 0 desyncs to frame 4542 |

Mario Kart 64's contents compress well, so the network saving is about 1 MB; the 15 MB not read and packed at each join is the larger part. Not run: a room through mm with real clients, other Virtual Console consoles or WiiWare.
