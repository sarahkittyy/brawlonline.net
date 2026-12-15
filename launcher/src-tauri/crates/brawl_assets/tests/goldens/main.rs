//! The crate against what the TypeScript gave for the same inputs: tests/golden/<name>.json, made by
//! tests/golden/<name>.golden.ts (`node src-tauri/tools/golden/run.js <script> > <json>` from `launcher/`).

#[path = "../common/mod.rs"]
mod common;

mod deflate;
#[cfg(windows)]
mod exec;
mod extract;
mod fat;
mod file_head;
mod font;
mod formats;
mod real_data;
mod sound;
mod wav_no_channels;
