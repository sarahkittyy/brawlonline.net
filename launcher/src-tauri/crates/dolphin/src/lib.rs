//! The launcher's Dolphin core: the running emulator processes ([`instance`]), the Dolphin manager
//! that starts, closes, installs and moves them ([`manager`]), its endpoints ([`setup`], [`ipc`])
//! and the other crates' traits implemented on it ([`for_others`]). README.md has the design
//! (state, locks, interleaving), what the app gives it, the decided behaviours and the tests.

pub mod for_others;
pub mod instance;
pub mod ipc;
pub mod leftover_makers;
pub mod maker_process;
pub mod manager;
pub mod nand_copy;
pub mod setup;
