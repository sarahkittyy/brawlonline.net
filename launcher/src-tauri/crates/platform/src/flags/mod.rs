//! The launcher's config flags.

pub mod flag_builder;
#[allow(clippy::module_inception)]
pub mod flags;

pub use flag_builder::{FlagBuilder, FlagValue};
pub use flags::{get_config_flags, ConfigFlags};
