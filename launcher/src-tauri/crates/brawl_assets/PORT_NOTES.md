# ppo-brawl-assets: port notes

The port of `launcher/src/brawl_assets` (the game's archives, textures, fonts and sounds; PNG, WAV and
TrueType writers; FAT32 images; the launcher's look extracted from a player's own disc and SD card).

## Shape of the crate

- Everything is synchronous. The TypeScript awaited one file operation after the other; a caller on the
  async runtime runs these on a blocking thread (`tokio::task::spawn_blocking`).
- Bytes are `Vec<u8>` / `&[u8]` where the TypeScript had a `Buffer`. Errors are `Error { message, kind }`
  (`src/js.rs`) with the original's message; `kind` tells a `RangeError` of a Buffer read, a `FatError`
  and a file system error (with Node's `code`) from a plain `Error`. File system errors have Node's text
  (`ENOENT: no such file or directory, open '...'`) from `ppo_common::node_error`.
- `src/js.rs` has what the TypeScript took from Node's `Buffer` and from JavaScript's numbers: reads that
  throw past the end with Node's message, `buf[i]` that is `undefined` there, `subarray` and
  `toString("latin1")` that clamp, `Math.round`, V8's `Math.hypot`, `ToInt32`/`ToUint32`, UTF-16 lengths.
- A JavaScript `enum` of numbers is a module of `u32` constants (`gx_format::I4`, `sound_type::WAVE`, ...),
  since the parsers keep whatever number a file has.
- A `Map`/`Set` whose order shows is an `IndexMap`/`IndexSet`.
- `formats::container::walk` is an iterator of `Result<ContainerNode>`: like the generator, it parses an
  archive only when the node after it is asked for.

## PNG bytes: Node's zlib is Chromium's

`png.ts` compresses with `zlib.deflateSync(raw, { level: 9 })`. The launcher's Electron (34.5.8, Node
20.19.1, `process.versions.zlib` = `1.3.0.1-motley`) has Chromium's zlib, whose deflate gives other bytes
than stock zlib 1.3.1 for the same input and level (100 bytes of text: 48 bytes against 47): it hashes four
bytes of the input with a multiplication (`chromium_zlib_hash`), where stock zlib hashes three with shifts,
so it finds other matches. No Rust crate has that. `src/deflate.rs` is a port of Chromium 132's
`deflate.c` and `trees.c` for level 9 (`deflate_slow`, the plain C `longest_match`, the window with its
8 bytes of padding, `LIT_MEM`), checked against 529 inputs up to 4 MB (`tests/golden/deflate.json`): the
same bytes for every one. The hash is plain arithmetic in Chromium's source too when the CPU has no CRC32
instructions, and gives the same on all CPUs: the SIMD path is only taken for the CRC-32 of gzip, which
this does not use. A later Electron with another zlib would change the TypeScript launcher's PNG bytes;
the Rust launcher keeps these.

## Ported

| TypeScript | Rust | Tests ported / in the original | Golden cases |
| --- | --- | --- | --- |
| `formats/lz77.ts` | `src/formats/lz77.rs` | 7 / 7 (`tests/ported/lz77.rs`) | formats.json: 183 compress, 939 decompress |
| `formats/gx.ts` | `src/formats/gx.rs` | 11 / 11 (`tests/ported/gx.rs`) | formats.json: 16 sizes, 60 palettes, 594 decodes |
| `formats/arc.ts` | `src/formats/arc.rs` | 2 / 2 (`tests/ported/archives.rs`) | formats.json: 280 |
| `formats/u8.ts` | `src/formats/u8.rs` | 1 / 1 (archives) | formats.json: 280 |
| `formats/brres.ts` | `src/formats/brres.rs` | 2 / 2 (archives) | formats.json: 350 parses, 350 texture lists with decodes |
| `formats/container.ts` | `src/formats/container.rs` | 1 / 1 (archives) | formats.json: 150 walks |
| `formats/rfnt.ts` | `src/formats/rfnt.rs` | 3 / 3 (`tests/ported/rfnt.rs`) | font.json: 450 parses, 5 tables of all 65536 codes |
| `formats/dsp_adpcm.ts` | `src/formats/dsp_adpcm.rs` | 6 / 6 (`tests/ported/dsp_adpcm.rs`) | sound.json: 281 |
| `formats/rwsd.ts` | `src/formats/rwsd.rs` | in brsar's | sound.json: 450 |
| `formats/brsar.ts` | `src/formats/brsar.rs` | 4 / 4 (`tests/ported/brsar.rs`) | sound.json: 440 |
| `formats/sawnd.ts` | `src/formats/sawnd.rs` | in brsar's | sound.json: 361 |
| `png.ts` | `src/png.rs`, `src/deflate.rs` | 3 / 3 (`tests/ported/png.rs`) | deflate.json: 529; font.json: 64 PNGs, 40 CRCs |
| `wav.ts` | `src/wav.rs` | 2 / 2 (`tests/ported/wav.rs`) | sound.json: 60 writes, 195 reads |
| `font/trace.ts` | `src/font/trace.rs` | in rfnt's | font.json: 300 (every coordinate's bits) |
| `font/ttf.ts` | `src/font/ttf.rs` | in rfnt's | font.json: 575 fonts written and read back, 6 refused |
| `font/convert.ts` | `src/font/convert.rs` | 2 / 2 (rfnt) | font.json: 50 fonts (TTF, sheets, metrics text) |
| `fat32.ts` | `src/fat32.rs` | 4 / 4 (`tests/ported/fat32.rs`; the SD source case is in `tests/ported/sources.rs`), and 1 of the port's own for `read_file_head` | fat.json: 346 damaged images read, and the reader's whole view in the 171 below; file_head.json: `readFileHead` (main's 7518f791f) on 6 images (FAT32 with and without a partition table, FAT16, each whole and with a fragmented file's chain cut after its first cluster), 18 paths (other spellings, folders, the root, missing) by 16 lengths (-1, 0, around the sector and the files' sizes, past them) |
| `fat32_writer.ts` | `src/fat32_writer.rs` | 7 / 7 (`tests/ported/fat32_writer.rs`) | fat.json: 154 volumes (whole and damaged), 121 runs of writes with the image left, 7 files that are no image |
| `testing/fat_image.ts` | `src/testing/fat_image.rs` | used by both | fat.json: 42 built images, 8 empty ones, 9 patterns |

| `catalog.ts` | `src/catalog.rs` | used by the others' | extract.json: the tables whole (roles, candidates, 45 characters), 234 stock names made, 216 read back, 25 card names |
| `sources.ts` | `src/sources.rs`, `src/node_path.rs` | 5 / 5 (`tests/ported/sources.rs`) | extract.json: 40 folders and images opened and read (10 disc roots, 4 disc folders, 11 cards as folders, FAT16 and FAT32 images, 15 layered reads), 30 disc images through a DolphinTool that is a function (every call's arguments, what is left in the scratch folder) |
| `sounds.ts` | `src/sounds.rs` | 7 / 7 (`tests/ported/sounds.rs`, with extract's) | in the 70 extractions below |
| `items.ts` | `src/items.rs` | 3 / 3 (`tests/ported/items.rs`) | extract.json: 40 archives (with the stages') |
| `stages.ts` | `src/stages.rs` | 3 / 3 (`tests/ported/stages.rs`) | extract.json: the same 40, and 12 other lists into other folders |
| `extract.ts` | `src/extract.rs` | 2 / 2 (`tests/ported/extract.rs`) | extract.json: 70 extractions (2896 files written, the manifest's text, the progress), 83 manifests changed by hand and filled in again, 15 cards' files kept |
| `integration.test.ts` | `tests/ported/integration.rs` | 8 / 8 (left out when the game files are not on the machine) | `tests/goldens/real_data.rs`, see below |
| `cli.ts` | `examples/cli.rs` | none in the original | none; its output compared by hand, see below |

`cargo test -p ppo-brawl-assets`: 2 unit tests, 83 ported tests, 9 golden tests (7891 cases).

### How the golden files work

`tests/golden/<name>.golden.ts` runs the TypeScript (`node src-tauri/tools/golden/run.js <script> >
<name>.json`, from `launcher/`); `tests/goldens/<name>.rs` runs the same cases in Rust. Inputs are fixtures
described in the file (`tests/golden/lib.ts` `Node`: bytes from a seed, or one of the original's builders
over fixtures, or a damaged copy of one: a few changed bytes and sometimes a cut), built the same way on
both sides (`tests/common/mod.rs`). An answer is the parsed structure as JSON (bytes as size and SHA-256),
or the message of what was thrown; long answers are held as the SHA-256 of their JSON text.
`GOLDEN_FULL=1` writes every answer out in full, and `PPO_GOLDEN_DIR=<folder>` makes the Rust tests read
the golden files from there: that is how to see what differs when a hash does not match.

About half of the parser cases are damaged files, so the error paths (which message, from which read) are
compared too. Not kept: cases where Node ended with `Array buffer allocation failed` (a damaged header
naming gigabytes), which depends on the machine.

### FAT images

- `FatImage` and `Fat32Volume` take `&mut self` / `&self` and return `Result`; `FatImage::stat` and `exists`
  never fail (as the original's never reject) but return `Result` like the rest.
- `Fat32Volume::open(path)` is read-only, `open_with(path, writable)` the original's `{ writable }`.
- The date and time of a new entry is the local clock's (`chrono::Local`), as `new Date()`'s getters are.
  `Fat32Volume::set_now(Some(FatDateTime { .. }))` holds it still: the golden script replaces
  `Date.prototype`'s getters for the same reason, and other packages' golden tests of files written to a
  card need it too.
- `testing::fat_image` is a public module of the crate (not test-only): the tests of other packages build
  their cards with it, as the TypeScript's do.
- fat.json writes an image down as its size, the length up to its last byte that is not zero, and the
  SHA-256 of that much, which is the whole image without hashing megabytes of zeros. The 121 runs of
  writes are the cases of `fat32_writer.test.ts` and 110 seeded runs of `writeFile`, `mkdir`, `delete`,
  `flush`, reopening, `readFile`, `lookup` and `check` (names that are 8.3, lower case, long, of 13 and 26
  units, Unicode, an emoji, refused ones, dozens of one 8.3 stem; paths with backslashes and doubled
  slashes; a full card; a read-only one) on empty images of 1, 2, 4 and 8 sectors a cluster, with and
  without a partition table, and on built images, half of those damaged; with the clock at dates
  from 1601 to 2500. After each run: every answer, the volume's view, the image's bytes, `check()` after
  reopening, and all the reader finds. A case in which a name had half a surrogate pair is not kept. Then
  files written, flushed and checked in the folder `Project+` with the cluster in its entry made 0, 1 or
  an end mark, on a card with and without a partition table (see "Looks wrong in the original").

### The launcher's look (catalog, sources, sounds, items, stages, extract)

- A source is `trait GameFileSource` (`kind`, `label`, `read`, `close`); a file's bytes are
  `FileData = Arc<Vec<u8>>`, shared between the source's cache, the extraction's and the caller.
- `AssetManifest` is the JSON object itself (`serde_json::Map`, keys in JavaScript's order: number-like
  keys first, rising, then the others as they came), not a struct: `extract_missing_sounds` takes whatever
  an older or a hand-changed manifest.json has and writes it back with what it does not know kept, as the
  original does. `to_json_pretty()` is `JSON.stringify(manifest, null, 2)` (numbers through
  `ppo_common::js::number_to_string`, strings through `json_string`). `manifest["textures"]["button"]`
  reads it.
- `extractedAt` is the clock's (`chrono::Utc`, as `toISOString` writes it). The golden test checks its
  shape and puts the golden file's time in its place.
- `DiscIsoOptions::exec` is the original's `exec` (a function in place of DolphinTool, for tests);
  `default_exec` is `execFile(file, args, { windowsHide: true, maxBuffer: 16 MiB })` as Node 20.19.1 runs it:
  a batch file refused (`spawn EINVAL`), the program looked for as libuv's `search_path` does (a name with no
  extension only with `.com` and `.exe` added, a folder never), `spawn <file> <CODE>` with empty outputs for
  the codes Node emits and `spawn <CODE>` with none for those it throws, the input a pipe left open, the
  outputs decoded as they come and cut and the program ended at 16 MiB (`stdout maxBuffer length exceeded`),
  `Command failed: <file> <args>\n<stderr>`. exec.json (Windows): `DiscIsoSource` with the original's own
  `defaultExec` reading through a text file, a file with no extension, a folder, a batch file, a name with
  no extension beside the same name with `.exe`, `where.exe` and `tzutil.exe` failing, `attrib.exe`
  succeeding, and `findstr.exe` printing a 20 MiB disc's lines; the old code failed 6 of the 9. A program
  that fails printing nothing (where the error's own text is shown) is not among them: no program of
  Windows' was found that does so with these arguments; the text is Node's source's.
  `default_exec` is now `ppo_common::node_exec::exec_file_blocking` (the execFile proved against Node there).
  spawn.json (`tests/golden/spawn.golden.ts`, Windows): the original's `defaultExec` through `DiscIsoSource`
  starting ppo-common's stand-in as DolphinTool (a disc path with a space, a file path with one, a
  failure): command line, environment, working folder, start-up flags, inherited handles, console and job
  as the program saw them, and what the source gave back. The port's own execFile before failed all 3:
  it quoted the program's path (`"<dir>\tool\DolphinTool.exe" extract ...`), libuv leaves a path with no
  space unquoted.
- `extract_stage_icons_of(sd, write_file, list, dir)` is `extractStageIcons` with its two last
  arguments given (the other games' stage icons use them); `SdSource::open_at` and `from_fat_at`
  likewise.
- `src/node_path.rs` gives on ppo-common's `path.join`, `path.dirname` (`ppo_common::node_path`, checked
  against Node 20.19.1 there), `os.tmpdir()` and `fs.mkdtemp` (`ppo_common::node_os`); `src/js.rs`'s
  `to_uint32`, `to_int32`, `math_round`, `math_hypot`, `number_to_string`, `utf16_len` and `trim_end` are
  ppo-common's `js` (work package 25: `number_to_string` was right for whole numbers only, and
  `Math.round(-0.2)` was 0, not -0; nothing in the golden files differs).
- extract.json: a made-up disc and card per case (the catalog's archives with the textures, fonts, stock
  icons and sounds the roles look for, some of another size, in another entry, compressed, missing or
  damaged; the card a folder, a FAT16 or a FAT32 image), extracted with `extractBrawlAssets`. Compared:
  the text of manifest.json, every file written (SHA-256), every progress call, then `keepSdFiles` with
  and without the disc (the folder left), then up to three rounds of the manifest changed by hand (fields
  deleted, of other types, other key orders, texts that are no manifest) and `extractMissingSounds`,
  with what it returned or threw, the manifest left and the files. The scratch folder's path is `<tmp>`
  in the file; it was made on Windows, and the test gives such paths Windows separators elsewhere (not
  run elsewhere yet).
- `cli.ts` is a developer tool, not part of the launcher: it runs the extraction into a folder
  (`--disc-folder` or `--iso` with `--dolphin-tool`, `--sd`, `--out`, `--all-costumes`), lists every
  texture and font of an archive (`survey <disc|sd>:<path> [<regex>]`), lists the sound archive's sounds
  (`sounds [<regex>] [--details]`) and decodes one sound to a WAV file (`sound-export <name|id> <out.wav>
  [--origin disc|sd]`). It is `examples/cli.rs` (`cargo run -p ppo-brawl-assets --example cli -- ...`).
  Its filters are the `regex` crate's expressions where the original's are JavaScript's. Run here beside
  the original on the real game files (4 surveys, the 10347 sounds listed, 473 of them with details, 3
  exports, the usage, a whole extraction): the same output, line for line, but for the seconds taken.
- `tests/goldens/real_data.rs` compares, file by file, what the port extracts from the real game files with
  what the original extracted from them into a folder (`tests/golden/real_data.ts <folder>`, then
  `BRAWL_ASSETS_REFERENCE=<folder>`); left out when the variable is not set, and nothing of it is
  committed. Run here on 2026-12-14 with the Brawl disc folder and the P+ card image of this machine:
  1001 files with the card and every costume, 153 from the disc alone, the 6 and 5 files kept from the
  card with and without the disc: all the same bytes (manifest.json but for its time).

File deletes and renames are libuv's: the `fs.promises.rm` calls (with recursive and force: keepSdFiles' scratch
folder, `.partial` and `dest_dir`, a disc image source's temporary folder; with force: a file DolphinTool
extracted, once read) are ppo-common's `node_fs::rm_blocking` (the promise version's steps on this crate's own
thread), keepSdFiles' rename `node_fs::rename_sync` (MoveFileExW). Rust's delete freed at once the name of a
file another program holds open shared for delete, where libuv leaves it pending:
`tests/ported/extract.rs`' `does_not_replace_the_kept_files_while_another_program_holds_one_open` (not in the
original's tests) failed with it.

## Fixes of main ported after the port

- `7518f791f` (bug reports #664, #692): `FatImage.readFileHead(path, length)` is `FatImage::read_file_head(path,
  length: i64)`: a file's first `min(length, size)` bytes read from its chain, nothing past them; a folder or a missing
  path is `FAT: no such file: <path>` (readFile says `is a directory` for a folder); a negative length gives no bytes,
  as the original's `subarray(0, n)` does; a chain shorter than those bytes is `FAT: file is shorter than its
  directory entry`. ppo-dolphin-mods' `fighter_relocs` reads fighter files' ARC headers with it.

## Left to do

Nothing of `src/brawl_assets`.

## Needs from others

- `ppo_common::items::ITEM_SWITCH` and `ppo_common::stages::{PPLUS_STAGES, stage_icon_texture, StageInfo}`
  are there since 1b60d9c17; `items.rs` and `stages.rs` use them.
- The workspace's `Cargo.lock` gains this crate's dependencies (`chrono`, `encoding_rs`, `flate2`,
  `indexmap`, `sha2` for tests, `regex` for the example) when it is built; it is not committed from here.

## Differences from the original (deliberate)

- Shift-JIS fonts (`code_to_unicode`): `encoding_rs` follows the WHATWG table, which has private use
  characters under the lead byte 0xF9 where Electron's `TextDecoder` (ICU 74) has none. Those 188 codes
  are refused here as there; with that, all 65536 codes agree (font.json).
- Memory for a size a file names (`lz77` decompress, `decode_png`) is asked for without ending the
  process when there is none: the error is Node's `Array buffer allocation failed`.
- `decode_wav` fills its channels as it reads, so a `data` length the file does not have ends at the first
  sample past the end (Node's message for that read) without first asking for memory of that length.
- `decode_png` reports a damaged IDAT with flate2's message, not Node's zlib's (it reads what
  `encode_png` wrote; nothing in the launcher shows its errors).
- `ParsedTtf::family_name` of a damaged name table: half of a surrogate pair on its own becomes U+FFFD
  (a Rust string cannot hold it). The reader is for tests.
- FAT long names: the same for a name on a card with half of a surrogate pair in it (U+FFFD in the name
  the reader and the volume give; a long name's parts are joined as UTF-16 first, so a pair across two
  slots is whole).
- `FatImage::open` and `Fat32Volume::open` of a folder: Node opens a folder on Windows (for reading and
  for writing) and the first read fails with `EISDIR: illegal operation on a directory, read`; Windows
  does not open one for Rust, so that error is made here when the path is a folder.

- `read_manifest` reads with serde_json, which refuses three things `JSON.parse` takes: a number past
  a double's range (`1e999`, Infinity in JavaScript), an escaped half of a surrogate pair on its own, and
  nesting deeper than 128. Such a manifest.json counts as not there (the original never writes one).
- A manifest.json changed by hand so that `sounds`, `missing` or `warnings` is of another type makes the
  original throw a `TypeError`; the port gives the same messages as the TypeScript run unbundled
  (`(manifest.missing ?? []).filter is not a function`, ...), which the bundled launcher words after its
  own variable names.
- `default_exec` off Windows: the program is looked for by the system as Node's is, and the split between
  emitted and thrown codes is Node's, but nothing of it has been compared there.
- `default_exec`, more than 16 MiB of output: where a piece read from the program ends depends on the pipe
  in both; with only ASCII the cut is at 16 MiB exactly, with other characters it can land a few characters
  apart (Node counts the piece's UTF-8 bytes and cuts it in UTF-16 units, as this does). Which of the
  program's outputs reached its limit first is a race between the two pipes in both.

## Looks wrong in the original

- `fat32_writer.ts` `freeSlots`: a file written into a folder whose directory entry names no cluster
  (first cluster 0 or 1, or an end mark: a damaged card) costs the image its first sector. The folder's
  chain is empty, so `chain[chain.length - 1]` is `undefined`; `setFat(undefined, ...)` marks FAT sector
  `NaN` as changed; `flush` then writes a sector of zeros at position `NaN`, which Node takes as "where
  the file is" (`GetOffset` of a number that is no safe integer is -1): a write that moves the file on,
  while Node's reads and writes at a position leave it where it was. So the first flush writes zeros over
  bytes 0-511 and 512-1023 (once for each of the two FATs): the boot sector and FSInfo (the FSInfo update
  after it then finds no signature and writes nothing), or the partition table and the sector after it;
  the next flush that has the sector NaN goes on at 1024, and so on. Ported as is: the volume keeps where
  the file is (`cursor`) and writes the sector NaN there; the dirty sectors are sorted as V8 sorts
  `(a, b) => a - b` with a NaN among them (`v8_sort_numbers`: V8's first run and binary insertion, which
  is all of V8's TimSort below 64 sectors; above that V8 merges runs and the NaN may be written at another
  point of the flush, which only matters once the zeros have reached the FAT, 16 flushes on). Golden cases
  in fat.json (6, the old code failed them: no zeros written) and `tests/goldens/fat.rs`
  `a_folder_with_no_cluster_costs_the_card_its_first_sectors_as_in_the_original`.
- `fat32_writer.ts` on a read-only volume: `writeFile` over an existing file frees the file's clusters in
  the FAT in memory before the first write fails with `image opened read-only`, so `freeClusters()` and
  `check()` of that volume are wrong from then on (nothing reaches the image). Ported as is.
- `fat32.ts` `readChain` of a file whose chain is shorter than its size gives
  `FAT: file is shorter than its directory entry`; `fat32_writer.ts` `readFile` gives the shorter bytes
  without a word. Ported as is.
- `wav.ts` `decodeWav`: a `fmt ` chunk with 0 channels and a `data` chunk that is not empty never
  returns (`frames` is Infinity and the loop over frames has no channel to read from), and keeps its
  thread busy; an empty `data` chunk gives no channels (`frames` is NaN). Ported as is (a busy loop).
  Nothing in the launcher decodes a WAV file outside tests and `cli.ts`. `tests/golden/wav_no_channels.golden.ts`
  decodes data of 0, 1 and 1000 bytes in a worker given 3 s: the first answers, the others do not;
  `tests/goldens/wav_no_channels.rs` does the same on threads (the old code answered `WAV: no channels`
  and failed it).
- `formats/brres.ts` `buildBrres` (a test builder): the root group's size counts
  `8 + folderGroupOffs.length`, the number of folders where the group's bytes were meant. Ported as is.
- `formats/lz77.ts` run-length streams (0x30): bytes read past the end of the input count as zeros, so a
  cut stream decompresses to its full size padded with zeros instead of failing as the LZ77 ones do.
  Ported as is.
- `png.ts`: the bytes of a PNG depend on the zlib inside the Electron the launcher ships with (see above).
- `extract.ts` `keepSdFiles` opens the disc, then makes its scratch folder outside the `try`: when that
  fails, the disc is not closed (an ISO source's own scratch folder stays). Ported as is.
- `extract.ts` `extractStocks`: one stock icon that cannot be decoded (a colour-indexed texture without
  its palette) ends the whole step: the characters after it are neither extracted nor recorded missing,
  and the manifest says `stocks` is missing while it lists the ones before. Ported as is.
- `extract.ts` `extractItems` / `extractStages` on a manifest whose `missing` is no list: the `catch`
  that is meant to record the failure fails the same way, so `extractMissingSounds` throws. Ported as is.
- `sources.ts` `DiscFolderSource.read` / `SdSource.read` of a path that is a folder: a folder card gives
  `EISDIR: illegal operation on a directory, read` where an image card gives `null`. Ported as is.
