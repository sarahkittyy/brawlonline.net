//! common/constants.ts: the launcher's version, from release/app/package.json.

use std::sync::OnceLock;

const PACKAGE_JSON: &str = include_str!("../../../../release/app/package.json");

/// `appVersion`: the `version` of release/app/package.json this launcher was built from.
pub fn app_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let pkg: serde_json::Value = serde_json::from_str(PACKAGE_JSON).expect("release/app/package.json is JSON");
        pkg["version"].as_str().expect("release/app/package.json has a version").to_owned()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_version_is_the_packages() {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../release/app/package.json"),
        )
        .unwrap();
        let pkg: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(super::app_version(), pkg["version"].as_str().unwrap());
        assert!(!super::app_version().is_empty());
    }
}
