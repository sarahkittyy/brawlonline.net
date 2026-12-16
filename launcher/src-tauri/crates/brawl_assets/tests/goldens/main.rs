//! The crate against recorded reference answers for the same inputs: tests/golden/<name>.json (README.md,
//! "Tests").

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
