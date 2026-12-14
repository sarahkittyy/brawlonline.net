//! A staging build's environment, from main.ts:
//!
//! A staging build (tools/staging) carries its environment in `<resources>/staging-env.json`, so it
//! keeps its own profile and servers however it is started (the Dock, Finder, the .exe). Releases
//! never have the file. Only `PPO_*` keys, and a variable already set wins (`run --profile b`).

use serde_json::Value;
use std::path::{Path, PathBuf};

/// `<resources>/staging-env.json` of a packaged launcher; an unpackaged one reads none.
pub fn staging_env_file(packaged: bool, resources_path: &Path) -> Option<PathBuf> {
    packaged.then(|| resources_path.join("staging-env.json"))
}

/// The variables the file sets, in its order: `PPO_*` keys with string values that `env` does not
/// have yet. `Err` is the text the original prints (`staging-env.json: <the JSON error>`).
pub fn staging_env_variables(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<(String, String)>, String> {
    let staging_env: Value = serde_json::from_str(text).map_err(|err| format!("staging-env.json: {err}"))?;
    // Object.entries of anything that is not an object with keys gives nothing (an array's entries
    // are its indices, which are not PPO_ keys).
    let Value::Object(map) = staging_env else {
        // Object.entries(null) throws.
        if staging_env.is_null() {
            return Err("staging-env.json: TypeError: Cannot convert undefined or null to object".to_string());
        }
        return Ok(Vec::new());
    };
    let mut set: Vec<(String, String)> = Vec::new();
    for (key, value) in map {
        let Value::String(value) = value else { continue };
        if key.starts_with("PPO_") && env(&key).is_none() && !set.iter().any(|(k, _)| *k == key) {
            set.push((key, value));
        }
    }
    Ok(set)
}

/// Reads the file and sets the variables in this process, as main.ts does at its start. Returns what
/// it set. A file that cannot be read as JSON is reported on stderr and sets nothing.
///
/// Call it before any other thread of the process reads the environment.
pub fn apply_staging_env(packaged: bool, resources_path: &Path) -> Vec<(String, String)> {
    let Some(file) = staging_env_file(packaged, resources_path) else {
        return Vec::new();
    };
    if !file.exists() {
        return Vec::new();
    }
    let variables = match std::fs::read_to_string(&file) {
        Ok(text) => staging_env_variables(&text, &|name| std::env::var(name).ok()),
        Err(err) => Err(format!("staging-env.json: Error: {}", crate::node_error::message(&err, "open", &file, None))),
    };
    match variables {
        Ok(variables) => {
            for (key, value) in &variables {
                std::env::set_var(key, value);
            }
            variables
        }
        Err(message) => {
            eprintln!("{message}");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // main.ts's block has no test of its own; these pin its rules.
    #[test]
    fn takes_ppo_strings_that_are_not_set_yet() {
        let env = |name: &str| (name == "PPO_USER_DATA_DIR").then(|| "already".to_string());
        let text = r#"{"PPO_ACCOUNTS_URL":"http://127.0.0.1:1","PPO_USER_DATA_DIR":"x","PATH":"no","PPO_N":5,"PPO_TEST_MODE":"1"}"#;
        assert_eq!(
            staging_env_variables(text, &env).unwrap(),
            vec![("PPO_ACCOUNTS_URL".to_string(), "http://127.0.0.1:1".to_string()), ("PPO_TEST_MODE".to_string(), "1".to_string())]
        );
        assert_eq!(staging_env_variables("[\"PPO_A\"]", &env).unwrap(), vec![]);
        assert!(staging_env_variables("{", &env).unwrap_err().starts_with("staging-env.json: "));
    }

    #[test]
    fn only_a_packaged_launcher_has_the_file() {
        let resources = Path::new("res");
        assert_eq!(staging_env_file(false, resources), None);
        assert_eq!(staging_env_file(true, resources), Some(resources.join("staging-env.json")));
    }
}
