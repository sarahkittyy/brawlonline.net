//! The cases of the TypeScript's `*.test.ts` files, one module per file, each test under the name of its case.

#[path = "../common/mod.rs"]
mod common;

mod archives;
mod brsar;
mod dsp_adpcm;
mod extract;
mod fat32;
mod fat32_writer;
mod gx;
mod integration;
mod items;
mod lz77;
mod png;
mod rfnt;
mod sounds;
mod sources;
mod stages;
mod wav;
