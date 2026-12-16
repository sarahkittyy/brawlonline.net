# ppo-brawl-assets

The game's archives, textures, fonts and sounds; PNG, WAV and TrueType writers; FAT32 images; and the
launcher's look extracted from a player's own disc and SD card.

## Shape of the crate

- Everything is synchronous: a caller on the async runtime runs these on a blocking thread
  (`tokio::task::spawn_blocking`).
- Errors are `Error { message, kind }` (`src/js.rs`); `kind` tells a `RangeError` of a buffer read, a
  `FatError` and a file system error (with Node's `code`) from a plain `Error`. File system errors have
  Node's text (`ENOENT: no such file or directory, open '...'`) from `ppo_common::node_error`; the page shows
  these messages.
- `src/js.rs` has the buffer reads and number rules the parsers follow: reads that fail past the end with
  Node's message, `buf[i]` that is `undefined` there, `subarray` and `toString("latin1")` that clamp,
  `Math.round`, V8's `Math.hypot`, `ToInt32`/`ToUint32`, UTF-16 lengths.
- A file format's enumeration of numbers is a module of `u32` constants (`gx_format::I4`,
  `sound_type::WAVE`, ...), since the parsers keep whatever number a file has.
- `formats::container::walk` is an iterator of `Result<ContainerNode>`: it parses an archive only when the
  node after it is asked for.

## PNG bytes

PNGs are compressed with zlib's deflate at level 9 as Chromium's zlib (`1.3.0.1-motley`, the zlib of Node
20.19) gives it, so the textures in a player's asset cache keep the bytes earlier launcher versions wrote.
Chromium's deflate gives other bytes than stock zlib 1.3.1 for the same input and level: it hashes four
bytes of the input with a multiplication (`chromium_zlib_hash`) where stock zlib hashes three with shifts,
so it finds other matches. No Rust crate has that. `src/deflate.rs` is Chromium 132's `deflate.c` and
`trees.c` for level 9 (`deflate_slow`, the plain C `longest_match`, the window with its 8 bytes of padding,
`LIT_MEM`), checked against 529 inputs up to 4 MB (`tests/golden/deflate.json`). The hash is plain
arithmetic and gives the same on all CPUs.

## Tests

- `tests/cases/`: the crate's cases, one module per area (archives, FAT32, sounds, extraction, ...).
  `tests/cases/integration.rs` reads the real game files and is left out when they are not on the machine.
- `tests/golden/<name>.json` is recorded reference data and `tests/goldens/<name>.rs` runs the same cases.
  Inputs are fixtures described in the file (bytes from a seed, a builder over fixtures, or a damaged copy
  of one: a few changed bytes and sometimes a cut), built by `tests/common/mod.rs`. An answer is the parsed
  structure as JSON (bytes as size and SHA-256), or the message of the error; long answers are held as the
  SHA-256 of their JSON text. `PPO_GOLDEN_DIR=<folder>` makes the tests read the golden files from there
  (files with every answer written out in full show what differs when a hash does not match). About half
  of the parser cases are damaged files, so the error paths (which message, from which read) are checked
  too.
- fat.json writes an image down as its size, the length up to its last byte that is not zero, and the
  SHA-256 of that much. Its runs of writes cover names that are 8.3, lower case, long, of 13 and 26 units,
  Unicode, an emoji and refused ones; paths with backslashes and doubled slashes; a full card and a
  read-only one; empty images of 1, 2, 4 and 8 sectors a cluster, with and without a partition table, and
  built images, half of them damaged; dates from 1601 to 2500.
- extract.json: a made-up disc and card per case, extracted with `extract_brawl_assets`; the text of
  manifest.json, every file written, every progress call, `keep_sd_files`, and manifests changed by hand
  and filled in again. The scratch folder's path is `<tmp>` in the file; the file was recorded on Windows,
  and on other systems a case whose answer holds a Windows path is let through.
- exec.json and spawn.json (Windows): `default_exec` through `DiscIsoSource` on programs that do not
  start, fail, succeed or print more than 16 MiB, and the command line, environment, handles, console and
  job DolphinTool is started with.
- `tests/goldens/real_data.rs` compares, file by file, an extraction of the real game files with a
  reference folder named by `BRAWL_ASSETS_REFERENCE` (left out when it is not set; the folder holds the
  game's art and is not committed).

## FAT images

- `FatImage::stat` and `exists` never fail but return `Result` like the rest.
- `Fat32Volume::open(path)` is read-only, `open_with(path, writable)` writable.
- The date and time of a new entry is the local clock's (`chrono::Local`).
  `Fat32Volume::set_now(Some(FatDateTime { .. }))` holds it still, for tests (other crates' tests of files
  written to a card need it too).
- `testing::fat_image` is a public module of the crate (not test-only): the tests of other crates build
  their cards with it.
- `FatImage::read_file_head(path, length)` (bug reports #664, #692): a file's first `min(length, size)`
  bytes read from its chain, nothing past them; a folder or a missing path is `FAT: no such file: <path>`;
  a negative length gives no bytes; a chain shorter than those bytes is `FAT: file is shorter than its
  directory entry`. ppo-dolphin-mods' `fighter_relocs` reads fighter files' ARC headers with it.
- `FatImage::open` and `Fat32Volume::open` of a folder fail at the first read with `EISDIR: illegal
  operation on a directory, read`.

## The launcher's look (catalog, sources, sounds, items, stages, extract)

- A source is `trait GameFileSource` (`kind`, `label`, `read`, `close`); a file's bytes are
  `FileData = Arc<Vec<u8>>`, shared between the source's cache, the extraction's and the caller.
- `AssetManifest` is the JSON object itself (`serde_json::Map`, keys in JavaScript's order: number-like keys
  first, rising, then the others as they came), not a struct: `extract_missing_sounds` takes whatever an
  older or a hand-changed manifest.json has and writes it back with what it does not know kept.
  `to_json_pretty()` writes it with 2-space indents (numbers through `ppo_common::js::number_to_string`).
  `extractedAt` is the clock's, in `toISOString`'s form.
- `read_manifest` reads with serde_json, which refuses a number past a double's range, an escaped half of a
  surrogate pair on its own, and nesting deeper than 128: such a manifest.json counts as not there (the
  launcher never writes one).
- `DiscIsoOptions::exec` replaces DolphinTool with a function, for tests. `default_exec` is
  `ppo_common::node_exec::exec_file_blocking` (`windowsHide`, a 16 MiB `maxBuffer`): a batch file refused
  (`spawn EINVAL`), the program looked for as libuv's `search_path` does, `Command failed: <file>
  <args>\n<stderr>`, the outputs cut and the program ended at 16 MiB (`stdout maxBuffer length exceeded`).
- `extract_stage_icons_of(sd, write_file, list, dir)` takes a list and a folder (the other games' stage
  icons use them); `SdSource::open_at` and `from_fat_at` likewise.
- File deletes and renames are libuv's: the `rm` calls (keepSdFiles' scratch folder, `.partial` and
  `dest_dir`, a disc image source's temporary folder, a file DolphinTool extracted once read) are
  ppo-common's `node_fs::rm_blocking`, keepSdFiles' rename `node_fs::rename_sync` (MoveFileExW). Rust's
  own delete frees at once the name of a file another program holds open shared for delete, where libuv
  leaves it pending (`does_not_replace_the_kept_files_while_another_program_holds_one_open`).
- `examples/cli.rs` is a developer tool, not part of the launcher (`cargo run -p ppo-brawl-assets --example
  cli -- ...`): it runs the extraction into a folder, lists every texture and font of an archive
  (`survey`), lists the sound archive's sounds (`sounds`) and decodes one sound to a WAV file
  (`sound-export`). Its filters are the `regex` crate's expressions.

## Decided behaviours

- Shift-JIS fonts (`code_to_unicode`): the 188 codes under the lead byte 0xF9 (private use characters in
  the WHATWG table `encoding_rs` follows) are refused, as Chromium's `TextDecoder` (ICU 74) refuses them;
  every other code is decoded as there (font.json).
- Memory for a size a file names (`lz77` decompress, `decode_png`) is asked for without ending the process
  when there is none: the error is `Array buffer allocation failed`.
- `decode_wav` fills its channels as it reads, so a `data` length the file does not have ends at the first
  sample past the end. A `fmt ` chunk with 0 channels and a `data` chunk that is not empty never returns
  and keeps its thread busy; an empty one gives no channels (`tests/goldens/wav_no_channels.rs`). Nothing
  in the launcher decodes a WAV file outside tests and the CLI.
- `decode_png` reports a damaged IDAT with flate2's message.
- Half of a surrogate pair on its own in a TrueType name table or a FAT long name becomes U+FFFD (a long
  name's parts are joined as UTF-16 first, so a pair across two slots is whole).
- A manifest.json changed by hand so that `sounds`, `missing` or `warnings` is of another type gives a
  `TypeError`'s message (`(manifest.missing ?? []).filter is not a function`, ...).
- `fat32_writer`'s `free_slots`: a file written into a folder whose directory entry names no cluster
  (first cluster 0 or 1, or an end mark: a damaged card) costs the image its first sectors. The folder's
  chain is empty, so FAT sector "NaN" is marked changed, and `flush` writes a sector of zeros for it at
  the position the file is at, moving it on: the first flush writes zeros over bytes 0-511 and 512-1023
  (once for each FAT), the boot sector and FSInfo (the FSInfo update then finds no signature and writes
  nothing), or the partition table and the sector after it; the next such flush goes on at 1024. The dirty
  sectors are sorted as V8 sorts `(a, b) => a - b` with a NaN among them (`v8_sort_numbers`). Checked by
  fat.json and `a_folder_with_no_cluster_costs_the_card_its_first_sectors`.
- `fat32_writer` on a read-only volume: writing over an existing file frees the file's clusters in the FAT
  in memory before the first write fails with `image opened read-only`, so `free_clusters()` and `check()`
  of that volume are wrong from then on (nothing reaches the image).
- `fat32`'s `read_chain` of a file whose chain is shorter than its size gives `FAT: file is shorter than
  its directory entry`; `fat32_writer`'s `read_file` gives the shorter bytes.
- `brres`' `build_brres` (a test builder): the root group's size counts 8 + the number of folders.
- LZ77 run-length streams (0x30): bytes read past the end of the input count as zeros, so a cut stream
  decompresses to its full size padded with zeros instead of failing as the LZ77 ones do.
- `keep_sd_files` opens the disc, then makes its scratch folder: when that fails, the disc is not closed
  (an ISO source's own scratch folder stays).
- `extract_stocks`: one stock icon that cannot be decoded (a colour-indexed texture without its palette)
  ends the whole step: the characters after it are neither extracted nor recorded missing.
- `extract_items` / `extract_stages` on a manifest whose `missing` is no list: recording the failure fails
  the same way, so `extract_missing_sounds` fails.
- `DiscFolderSource::read` / `SdSource::read` of a path that is a folder: a folder card gives `EISDIR:
  illegal operation on a directory, read` where an image card gives `None`.
- `default_exec` with more than 16 MiB of output: where a piece read from the program ends depends on the
  pipe; with only ASCII the cut is at 16 MiB exactly, with other characters it can land a few characters
  apart (the piece's UTF-8 bytes are counted and it is cut in UTF-16 units).
