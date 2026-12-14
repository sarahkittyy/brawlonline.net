//! Port of `main/flags/flags.ts`.

use super::flag_builder::{FlagBuilder, FlagValue};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFlags {
    pub enable_i18n: bool,
}

const ENABLE_I18N: &str = "--enable-i18n";

/// * `argv`: `process.argv` (the executable first)
/// * `env`: `process.env`
/// * `is_development`: `process.env.NODE_ENV === "development"`, which the build fixes: false in a
///   released launcher
pub fn get_config_flags(argv: Vec<String>, env: &dyn Fn(&str) -> Option<String>, is_development: bool) -> ConfigFlags {
    let flags = FlagBuilder::new(argv)
        .add_boolean_flag("enableI18n", env("ENABLE_I18N").as_deref(), true)
        .with_override("enableI18n", ENABLE_I18N)
        .build();
    let enable_i18n = flags.iter().find(|(k, _)| k == "enableI18n").is_some_and(|(_, v)| *v == FlagValue::Boolean(true));

    if is_development {
        // DEVELOPMENT_CONFIG_FLAG_OVERRIDES
        return ConfigFlags { enable_i18n: true };
    }

    ConfigFlags { enable_i18n }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        std::iter::once("exe").chain(args.iter().copied()).map(String::from).collect()
    }

    // flags.ts has no test file; these pin its three inputs.
    #[test]
    fn reads_the_variable_the_argument_and_development() {
        let none = |_: &str| None;
        let off = |name: &str| (name == "ENABLE_I18N").then(|| "0".to_string());
        assert_eq!(get_config_flags(argv(&[]), &none, false), ConfigFlags { enable_i18n: true });
        assert_eq!(get_config_flags(argv(&[]), &off, false), ConfigFlags { enable_i18n: false });
        assert_eq!(get_config_flags(argv(&["--enable-i18n"]), &off, false), ConfigFlags { enable_i18n: true });
        assert_eq!(get_config_flags(argv(&["--enable-i18n=false"]), &none, false), ConfigFlags { enable_i18n: false });
        assert_eq!(get_config_flags(argv(&["--enable-i18n=false"]), &none, true), ConfigFlags { enable_i18n: true });
        assert_eq!(serde_json::to_string(&ConfigFlags { enable_i18n: true }).unwrap(), r#"{"enableI18n":true}"#);
    }
}
