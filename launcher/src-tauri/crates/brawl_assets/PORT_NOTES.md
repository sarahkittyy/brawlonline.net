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
| `fat32.ts` | `src/fat32.rs` | 3 / 4 (`tests/ported/fat32.rs`; the SD source case waits for `sources`) | fat.json: 346 damaged images read, and the reader's whole view in the 171 below |
| `fat32_writer.ts` | `src/fat32_writer.rs` | 7 / 7 (`tests/ported/fat32_writer.rs`) | fat.json: 154 volumes (whole and damaged), 121 runs of writes with the image left, 7 files that are no image |
| `testing/fat_image.ts` | `src/testing/fat_image.rs` | used by both | fat.json: 42 built images, 8 empty ones, 9 patterns |

`cargo test -p ppo-brawl-assets`: 2 unit tests, 54 ported tests, 6 golden tests (7695 cases).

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
  reopening, and all the reader finds. A case in which a name had half a surrogate pair is not kept.

## Left to do

- `catalog.ts`, `sources.ts`, `sounds.ts`, `items.ts`, `stages.ts`, `extract.ts`
- `integration.test.ts`
- `cli.ts` (a developer tool; last, if at all)

## Needs from others

- `ppo_common::items::ITEM_SWITCH` and `ppo_common::stages::{PPLUS_STAGES, stage_icon_texture, StageInfo}`
  are there since 1b60d9c17; `items.rs` and `stages.rs` use them.
- The workspace's `Cargo.lock` gains this crate's dependencies (`chrono`, `encoding_rs`, `flate2`,
  `indexmap`, `sha2` for tests) when it is built; it is not committed from here.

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
- `Fat32Volume::free_slots` does not do what the original does for a folder with no cluster: see the
  first entry of the next section.
- `FatImage::open` and `Fat32Volume::open` of a folder: Node opens a folder on Windows (for reading and
  for writing) and the first read fails with `EISDIR: illegal operation on a directory, read`; Windows
  does not open one for Rust, so that error is made here when the path is a folder.

## Looks wrong in the original

- `fat32_writer.ts` `freeSlots`: a file written into a folder whose directory entry names no cluster
  (first cluster 0 or 1, or an end mark: a damaged card) costs the image its first sector. The folder's
  chain is empty, so `chain[chain.length - 1]` is `undefined`; `setFat(undefined, ...)` marks FAT sector
  `NaN` as changed; `flush` then writes a sector of zeros at position `NaN`, which Node takes as "where
  the file is", the start: the boot sector (or the partition table) is gone. Seen with the launcher's
  Electron: `writeFile("/D/x.txt")` after zeroing D's cluster in its entry, then `close()`, leaves 512
  zeros at offset 0. The port does everything else the same (the new clusters are allocated and written,
  linked from nowhere) but writes no such sector (`tests/goldens/fat.rs`,
  `a_folder_with_no_cluster_does_not_cost_the_card_its_first_sector`).
- `fat32_writer.ts` on a read-only volume: `writeFile` over an existing file frees the file's clusters in
  the FAT in memory before the first write fails with `image opened read-only`, so `freeClusters()` and
  `check()` of that volume are wrong from then on (nothing reaches the image). Ported as is.
- `fat32.ts` `readChain` of a file whose chain is shorter than its size gives
  `FAT: file is shorter than its directory entry`; `fat32_writer.ts` `readFile` gives the shorter bytes
  without a word. Ported as is.
- `wav.ts` `decodeWav`: a `fmt ` chunk with 0 channels and a `data` chunk that is not empty never
  returns (`frames` is Infinity and the loop over frames has no channel to read from). Here it is the
  error `WAV: no channels`.
- `formats/brres.ts` `buildBrres` (a test builder): the root group's size counts
  `8 + folderGroupOffs.length`, the number of folders where the group's bytes were meant. Ported as is.
- `formats/lz77.ts` run-length streams (0x30): bytes read past the end of the input count as zeros, so a
  cut stream decompresses to its full size padded with zeros instead of failing as the LZ77 ones do.
  Ported as is.
- `png.ts`: the bytes of a PNG depend on the zlib inside the Electron the launcher ships with (see above).
