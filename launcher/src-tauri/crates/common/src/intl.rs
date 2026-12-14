//! What V8 takes from ICU, as Electron 34's main process has it: ICU 74.2 (CLDR 44.1, Unicode 15.1). ICU4X 1.4 is
//! built from the same data (ICU4X 2 from CLDR 48 and Unicode 16, which order and normalize some characters
//! otherwise). Not a file of the TypeScript.
//!
//! - [`locale_compare`]: `a.localeCompare(b)`, ICU's collator for V8's default locale at tertiary strength.
//! - [`nfkc`]: `s.normalize("NFKC")`.
//!
//! (The same as ppo-database's `collation`, which this crate cannot depend on.)

use std::cmp::Ordering;
use std::sync::OnceLock;

use icu_collator::{Collator, CollatorOptions};
use icu_locid::Locale;

/// V8's default locale, as Electron's main process has it: ICU's default locale, which ICU takes from the system
/// (Windows: the user's locale; elsewhere `LC_ALL`, `LC_MESSAGES` or `LANG`), and "en-US" where that is none or
/// the POSIX locale. (Not the app's locale: `--lang` leaves the main process's `Intl` at the system's.)
pub fn default_locale() -> String {
    let system = system_locale().unwrap_or_default();
    // POSIX names: "sv_SE.UTF-8@euro" is sv-SE.
    let name = system.split(['.', '@']).next().unwrap_or("").replace('_', "-");
    match name.as_str() {
        "" | "C" | "c" | "POSIX" | "en-US-POSIX" => "en-US".to_string(),
        _ => match name.parse::<Locale>() {
            Ok(locale) if locale.id.language != icu_locid::subtags::Language::UND => locale.to_string(),
            _ => "en-US".to_string(),
        },
    }
}

#[cfg(windows)]
fn system_locale() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultLocaleName(name: *mut u16, length: i32) -> i32;
    }
    let mut buffer = [0u16; 85];
    // SAFETY: the buffer and its length in units are given together.
    let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 1 {
        return None;
    }
    // "de-DE_phoneb": the sort order after "_" is ICU's collation keyword, not part of the name.
    let name = String::from_utf16_lossy(&buffer[..length as usize - 1]);
    Some(name.split('_').next().unwrap_or("").to_string())
}

#[cfg(not(windows))]
fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
}

fn collator() -> &'static Collator {
    static COLLATOR: OnceLock<Collator> = OnceLock::new();
    COLLATOR.get_or_init(|| {
        let mut locale: Locale = default_locale().parse().unwrap_or_default();
        // Traditional Chinese (zh-TW, zh-HK): ICU 74 orders by stroke with Han before the other scripts. ICU4X 1.4's
        // zh-Hant has the stroke order without Han first; its zh-u-co-stroke has both.
        if locale.id.language.as_str() == "zh" && locale.extensions.unicode.keywords.is_empty() {
            let mut maximized = locale.clone();
            icu_locid_transform::LocaleExpander::new_extended().maximize(&mut maximized);
            if maximized.id.script.is_some_and(|script| script.as_str() == "Hant") {
                locale = "zh-u-co-stroke".parse().unwrap_or(locale);
            }
        }
        Collator::try_new(&(&locale).into(), CollatorOptions::new())
            .or_else(|_| Collator::try_new(&Default::default(), CollatorOptions::new()))
            .expect("the root collation is compiled in")
    })
}

/// `a.localeCompare(b)`: V8 answers -1, 0 or 1.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    collator().compare(a, b)
}

/// `s.normalize("NFKC")` with Unicode 15.1's data, as Node 20's ICU has it (Unicode 16 gave the outlined Latin
/// letters U+1CCD6.. compatibility forms, which Node 20 leaves as they are).
pub fn nfkc(s: &str) -> String {
    static NFKC: OnceLock<icu_normalizer::ComposingNormalizer> = OnceLock::new();
    NFKC.get_or_init(icu_normalizer::ComposingNormalizer::new_nfkc).normalize(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_16_compatibility_forms_are_left_as_they_are() {
        assert_eq!(nfkc("\u{FF2B}\u{212A}\u{FB00}"), "KKff");
        assert_eq!(nfkc("\u{1CCE0}"), "\u{1CCE0}");
    }
}
