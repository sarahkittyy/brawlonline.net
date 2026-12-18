//! The installed fonts' family names, for the theme picker's Pick Your Own list (renderer
//! components/theme_color_picker): the page sets the chosen name as a CSS font-family, which the web view finds
//! among the same installed fonts.

use std::sync::OnceLock;

/// The family names of the fonts installed on this computer (the OS's font folders; fontconfig's on Linux),
/// sorted without regard to case, each once. Read once a run: a font installed after it shows at the next start.
pub fn system_font_families() -> Vec<String> {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES
        .get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            families_of(db.faces().map(|face| &face.families[..]))
        })
        .clone()
}

/// One name per family: the English (US) name when the font has one, else its first. Names starting with "."
/// (macOS's hidden system faces) and empty ones are left out.
pub fn families_of<'a>(faces: impl Iterator<Item = &'a [(String, fontdb::Language)]>) -> Vec<String> {
    let mut names: Vec<String> = faces
        .filter_map(|names| {
            names
                .iter()
                .find(|(_, lang)| *lang == fontdb::Language::English_UnitedStates)
                .or_else(|| names.first())
                .map(|(name, _)| name.trim().to_string())
        })
        .filter(|name| !name.is_empty() && !name.starts_with('.'))
        .collect();
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use fontdb::Language::{English_UnitedStates as En, Japanese_Japan as Ja};

    #[test]
    fn one_english_name_per_family_sorted_without_case() {
        let faces: Vec<Vec<(String, fontdb::Language)>> = vec![
            vec![("Segoe UI".into(), En)],
            vec![("Segoe UI".into(), En)],
            vec![("メイリオ".into(), Ja), ("Meiryo".into(), En)],
            vec![("arial".into(), En)],
            vec![("Bahnschrift".into(), En)],
            vec![(".SF NS".into(), En)],
            vec![("  ".into(), En)],
            vec![("游ゴシック".into(), Ja)],
            vec![],
        ];
        assert_eq!(families_of(faces.iter().map(|f| &f[..])), ["arial", "Bahnschrift", "Meiryo", "Segoe UI", "游ゴシック"]);
    }

    #[test]
    fn this_computer_has_fonts() {
        let families = system_font_families();
        assert!(!families.is_empty());
        if cfg!(windows) {
            assert!(families.iter().any(|f| f == "Segoe UI"), "{families:?}");
        }
    }
}
