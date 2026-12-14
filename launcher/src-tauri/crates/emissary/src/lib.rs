//! EmissaryRecomp (`launcher/src/dolphin/emissary`): Brawl as a native PC program, an add-on the
//! launcher downloads, keeps up to date and plays Project+ with instead of Dolphin. One module per
//! TypeScript file, with the file's name; see PORT_NOTES.md for what is ported, what each module
//! takes as a parameter and where it differs.

pub mod abort;
pub mod close;
pub mod emissary;
pub mod error;
pub mod fetch;
mod fsx;
pub mod host_cpu;
pub mod ipc;
pub mod js_number;
pub mod launch;
pub mod setup;
pub mod types;
pub mod update_watch;

#[doc(hidden)]
pub mod test_support;
