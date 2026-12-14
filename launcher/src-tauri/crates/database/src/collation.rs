//! `a.localeCompare(b)`, which kysely's Migrator uses to order migrations that ran in the same
//! millisecond (and so which migration its "corrupted migrations" errors name).
//!
//! V8 compares with ICU's collator for its default locale, tertiary strength (case and accents
//! count), canonically equivalent texts equal. Electron 34 has ICU 74.2 (CLDR 44.1, Unicode 15.1):
//! ICU4X 1.4 is built from the same data, so it orders every text the same. (ICU4X 2.4, CLDR 48,
//! orders the letters added in Unicode 16 and some others otherwise: 835 of the golden file's
//! 35,184 pairs.)
//!
//! Lone surrogates: ICU 74 gives each one an implicit weight of its own, ICU4X takes it as U+FFFD.
//! No name that reaches the comparison can have one: the names are read from SQLite, and V8 makes
//! text read from SQLite well-formed (an invalid UTF-8 sequence becomes U+FFFD), which
//! `migrate_to_latest` does too.

use std::cmp::Ordering;
use std::sync::OnceLock;

use icu_collator::{Collator, CollatorOptions};
use icu_locid::Locale;

/// V8's default locale, as Electron's main process has it: ICU's default locale, which ICU takes
/// from the system (Windows: the user's locale; elsewhere `LC_ALL`, `LC_MESSAGES` or `LANG`), and
/// "en-US" where that is none or the POSIX locale. (Not the app's locale: `--lang=da` leaves the
/// main process's `Intl.Collator().resolvedOptions().locale` at the system's.)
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
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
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
        let locale: Locale = default_locale().parse().unwrap_or_default();
        Collator::try_new(&(&locale).into(), CollatorOptions::new())
            .or_else(|_| Collator::try_new(&Default::default(), CollatorOptions::new()))
            .expect("the root collation is compiled in")
    })
}

/// `a.localeCompare(b)` of two texts.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    collator().compare(a, b)
}

/// `a.localeCompare(b)` of two texts given as UTF-16 units (a lone surrogate is taken as U+FFFD:
/// see the module's note).
pub fn locale_compare_utf16(a: &[u16], b: &[u16]) -> Ordering {
    collator().compare_utf16(a, b)
}
