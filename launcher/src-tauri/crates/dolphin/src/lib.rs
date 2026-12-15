//! The launcher's Dolphin core (`launcher/src/dolphin`: `instance.ts`, `manager.ts`, `setup.ts`,
//! `ipc.ts`): the running emulator processes ([`instance`]) and the Dolphin manager that starts,
//! closes, installs and moves them ([`manager`]). See PORT_NOTES.md for what is ported, the
//! design (state, locks, interleaving) and what is left.

pub mod for_others;
pub mod instance;
pub mod ipc;
pub mod leftover_makers;
pub mod maker_process;
pub mod manager;
pub mod nand_copy;
pub mod setup;
