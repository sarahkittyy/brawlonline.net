//! Electron 34's `app.getLocale()`: Chromium's UI locale, as `l10n_util::GetApplicationLocale`
//! (ui/base/l10n/l10n_util.cc, Chromium 132) picks it at start. The launcher passes no `--lang`.
//!
//! * Windows: the user's regional format (`GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SNAME)`,
//!   which is ICU's default locale there: Electron does not hand Chromium the UI language list),
//!   resolved to a locale Chromium has strings for.
//! * Linux: GLib's `g_get_language_names()` (LANGUAGE, LC_ALL, LC_MESSAGES, LANG, each with its
//!   variants), the first that resolves.
//! * macOS: the first of the bundle's localizations the system prefers
//!   (`NSBundle.preferredLocalizations`), `_` as `-`, `en` as `en-US`.
//!
//! "Has strings for" is a file of Electron's (`locales/<locale>.pak`, `<locale>.lproj` on macOS);
//! the released launcher ships all of Electron's, listed here.

/// Electron 34's `locales/*.pak`.
pub const ELECTRON_LOCALES: &[&str] = &[
    "af", "am", "ar", "bg", "bn", "ca", "cs", "da", "de", "el", "en-GB", "en-US", "es", "es-419", "et", "fa", "fi", "fil", "fr", "gu",
    "he", "hi", "hr", "hu", "id", "it", "ja", "kn", "ko", "lt", "lv", "ml", "mr", "ms", "nb", "nl", "pl", "pt-BR", "pt-PT", "ro", "ru",
    "sk", "sl", "sr", "sv", "sw", "ta", "te", "th", "tr", "uk", "ur", "vi", "zh-CN", "zh-TW",
];

/// `HasStringsForLocale`: Electron's pak of that name is there. The name is a file name on a file
/// system that does not tell upper from lower case on Windows and (by default) macOS.
fn has_strings_for_locale(locale: &str) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        ELECTRON_LOCALES.iter().any(|l| l.eq_ignore_ascii_case(locale))
    } else {
        ELECTRON_LOCALES.contains(&locale)
    }
}

/// `l10n_util::CheckAndResolveLocale`.
pub fn check_and_resolve_locale(locale: &str) -> Option<String> {
    if has_strings_for_locale(locale) {
        return Some(locale.to_string());
    }

    // If there's a variant, skip over it so we can try without the region
    // code.  For example, ca_ES@valencia should cause us to try ca@valencia
    // before ca.
    if locale.contains('@') {
        return None;
    }

    // If the locale matches language but not country, use that instead.
    let lang = locale.split('-').next().unwrap_or("");
    if lang.len() < locale.len() {
        let region = &locale[lang.len() + 1..];
        let mut tmp_locale = lang.to_string();
        // Map es-RR other than es-ES to es-419 (Chrome's Latin American
        // Spanish locale).
        if lang.eq_ignore_ascii_case("es") && !region.eq_ignore_ascii_case("es") {
            tmp_locale.push_str("-419");
        } else if lang.eq_ignore_ascii_case("pt") && !region.eq_ignore_ascii_case("br") {
            // Map pt-RR other than pt-BR to pt-PT. Note that "pt" by itself maps to
            // pt-BR (logic below).
            tmp_locale.push_str("-PT");
        } else if lang.eq_ignore_ascii_case("zh") {
            // Map zh-HK and zh-MO to zh-TW. Otherwise, zh-FOO is mapped to zh-CN.
            if region.eq_ignore_ascii_case("hk") || region.eq_ignore_ascii_case("mo") {
                tmp_locale.push_str("-TW");
            } else {
                tmp_locale.push_str("-CN");
            }
        } else if lang.eq_ignore_ascii_case("en") {
            // Map Liberian and Filipino English to US English, and everything
            // else to British English.
            if region.eq_ignore_ascii_case("lr") || region.eq_ignore_ascii_case("ph") {
                tmp_locale.push_str("-US");
            } else {
                tmp_locale.push_str("-GB");
            }
        }
        if has_strings_for_locale(&tmp_locale) {
            return Some(tmp_locale);
        }
    }

    // Google updater uses no, tl, iw and en for our nb, fil, he, and en-US.
    // Note that pt-RR is mapped to pt-PT above, but we want pt -> pt-BR here.
    const ALIAS_MAP: &[(&str, &str)] = &[("en", "en-US"), ("iw", "he"), ("no", "nb"), ("pt", "pt-BR"), ("tl", "fil"), ("zh", "zh-CN")];
    for (source, dest) in ALIAS_MAP {
        if lang.eq_ignore_ascii_case(source) && has_strings_for_locale(dest) {
            return Some(dest.to_string());
        }
    }

    None
}

/// `GetApplicationLocaleInternalNonMac`: the first candidate that resolves, else en-US.
pub fn application_locale(candidates: &[String]) -> String {
    candidates.iter().find_map(|candidate| check_and_resolve_locale(candidate)).unwrap_or_else(|| "en-US".to_string())
}

/// `base::i18n::GetCanonicalLocale`: ICU's canonical form of a locale name, written as Chromium
/// writes it (`language[-Script][-REGION][@variant]`, "und" without a language).
///
/// ICU's own canonicalization knows more (three-letter language codes that have a two-letter one,
/// keywords, old names); this handles what a system's locale names are made of: `-` or `_` between
/// the parts, a POSIX codeset (`.UTF-8`, dropped) and a POSIX modifier (`@latin`, a variant).
pub fn canonical_locale(name: &str) -> String {
    let (main, modifier) = match name.split_once('@') {
        Some((main, modifier)) => (main, Some(modifier)),
        None => (name, None),
    };
    let main = main.split('.').next().unwrap_or("");
    let mut parts = main.split(['-', '_']);
    let language = parts.next().unwrap_or("").to_ascii_lowercase();
    let mut rest: Vec<&str> = parts.collect();
    let mut script = String::new();
    let mut region = String::new();
    if rest.first().is_some_and(|p| p.len() == 4 && p.bytes().all(|c| c.is_ascii_alphabetic())) {
        let p = rest.remove(0);
        script = format!("{}{}", p[..1].to_ascii_uppercase(), p[1..].to_ascii_lowercase());
    }
    let is_region = |p: &&str| (p.len() == 2 && p.bytes().all(|c| c.is_ascii_alphabetic())) || (p.len() == 3 && p.bytes().all(|c| c.is_ascii_digit()));
    if rest.first().is_some_and(is_region) {
        region = rest.remove(0).to_ascii_uppercase();
    }
    let mut variants: Vec<String> = rest.iter().filter(|p| !p.is_empty()).map(|p| p.to_ascii_lowercase()).collect();
    if let Some(modifier) = modifier.filter(|m| !m.is_empty() && !m.contains('=')) {
        variants.push(modifier.to_ascii_lowercase());
    }

    let mut result = if language.is_empty() { "und".to_string() } else { language };
    if !script.is_empty() {
        result.push('-');
        result.push_str(&script);
    }
    if !region.is_empty() {
        result.push('-');
        result.push_str(&region);
    }
    if !variants.is_empty() {
        result.push('@');
        result.push_str(&variants.join("_"));
    }
    result
}

/// GLib's `g_get_language_names()`: the languages the environment asks for, most wanted first, each
/// followed by its shorter forms, and "C" last.
///
/// `aliases` is the text of /usr/share/locale/locale.alias when the system has one.
pub fn glib_language_names(env: &dyn Fn(&str) -> Option<String>, aliases: Option<&str>) -> Vec<String> {
    // guess_category_value("LC_MESSAGES")
    let languages = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| env(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "C".to_string());
    let alias_table = read_aliases(aliases.unwrap_or(""));
    let mut names: Vec<String> = Vec::new();
    for language in languages.split(':') {
        append_locale_variants(&mut names, unalias_lang(language, &alias_table));
    }
    names.push("C".to_string());
    names
}

/// GLib's read_aliases: `alias value` lines; the first definition of an alias stays.
fn read_aliases(text: &str) -> Vec<(String, String)> {
    let mut table: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_matches(|c: char| c.is_ascii_whitespace());
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(split) = line.find(['\t', ' ', ':']) else { continue };
        let alias = &line[..split];
        let value = line[split + 1..].trim_start_matches(['\t', ' ']);
        let value = value.split(['\t', ' ']).next().unwrap_or("");
        if value.is_empty() {
            continue;
        }
        if !table.iter().any(|(a, _)| a == alias) {
            table.push((alias.to_string(), value.to_string()));
        }
    }
    table
}

fn unalias_lang<'a>(lang: &'a str, table: &'a [(String, String)]) -> &'a str {
    let mut lang = lang;
    for _ in 0..=30 {
        match table.iter().find(|(alias, _)| alias == lang) {
            Some((_, value)) if value != lang => lang = value,
            _ => break,
        }
    }
    lang
}

/// GLib's append_locale_variants: `language[_territory][.codeset][@modifier]` and every form with
/// fewer of the three parts, fullest first.
fn append_locale_variants(names: &mut Vec<String>, locale: &str) {
    const CODESET: u32 = 1;
    const TERRITORY: u32 = 2;
    const MODIFIER: u32 = 4;
    let uscore = locale.find('_');
    let dot = locale[uscore.unwrap_or(0)..].find('.').map(|at| at + uscore.unwrap_or(0));
    let after = dot.or(uscore).unwrap_or(0);
    let at = locale[after..].find('@').map(|i| i + after);
    let mut mask = 0;
    let at_pos = match at {
        Some(at) => {
            mask |= MODIFIER;
            at
        }
        None => locale.len(),
    };
    let dot_pos = match dot {
        Some(dot) => {
            mask |= CODESET;
            dot
        }
        None => at_pos,
    };
    let uscore_pos = match uscore {
        Some(uscore) => {
            mask |= TERRITORY;
            uscore
        }
        None => dot_pos,
    };
    let (language, territory, codeset, modifier) =
        (&locale[..uscore_pos], &locale[uscore_pos..dot_pos], &locale[dot_pos..at_pos], &locale[at_pos..]);
    for j in 0..=mask {
        let i = mask - j;
        if i & !mask == 0 {
            names.push(format!(
                "{language}{}{}{}",
                if i & TERRITORY != 0 { territory } else { "" },
                if i & CODESET != 0 { codeset } else { "" },
                if i & MODIFIER != 0 { modifier } else { "" },
            ));
        }
    }
}

/// `app.getLocale()` on Linux.
pub fn linux_locale(env: &dyn Fn(&str) -> Option<String>, aliases: Option<&str>) -> String {
    let candidates: Vec<String> = glib_language_names(env, aliases).iter().map(|name| canonical_locale(name)).collect();
    application_locale(&candidates)
}

/// `app.getLocale()` on Windows, from the user's locale name (`LOCALE_SNAME`, e.g. "de-DE"); `None`
/// when Windows gives none (ICU then takes "en_US").
pub fn windows_locale(user_locale_name: Option<&str>) -> String {
    // ICU reads the name with "_" as "-" and canonicalizes it.
    let default_locale = match user_locale_name {
        Some(name) => canonical_locale(&name.replace('_', "-")),
        None => "en-US".to_string(),
    };
    application_locale(&[default_locale])
}

/// `app.getLocale()` on macOS, from the first of the bundle's localizations that the system prefers
/// (a folder name of Electron's: "en", "en_GB", "pt_BR", "es_419", "zh_CN", "de").
pub fn mac_locale(preferred_localization: Option<&str>) -> String {
    match preferred_localization.map(|name| name.replace('_', "-")) {
        // On disk the "en-US" resources are just "en".
        Some(name) if name == "en" => "en-US".to_string(),
        Some(name) if !name.is_empty() => name,
        _ => "en-US".to_string(),
    }
}

/// Electron's `*.lproj` folders on macOS: its locales with `_` for `-`, and `en` for en-US.
pub fn mac_localizations() -> Vec<String> {
    ELECTRON_LOCALES.iter().map(|l| if *l == "en-US" { "en".to_string() } else { l.replace('-', "_") }).collect()
}

/// `app.getLocale()` on this system, once the app is ready (before that Electron answers "").
pub fn app_locale() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SNAME};
        // LOCALE_NAME_MAX_LENGTH
        let mut buffer = [0u16; 85];
        // SAFETY: a null locale name is LOCALE_NAME_USER_DEFAULT; the buffer's length is the one passed.
        let length = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_SNAME, buffer.as_mut_ptr(), buffer.len() as i32) };
        let name = (length > 0).then(|| String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]));
        windows_locale(name.as_deref())
    }
    #[cfg(target_os = "macos")]
    {
        mac_locale(mac::preferred_localization().as_deref())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let aliases = std::fs::read_to_string("/usr/share/locale/locale.alias").ok();
        linux_locale(&|name| std::env::var(name).ok(), aliases.as_deref())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use core_foundation::array::{CFArray, CFArrayRef};
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFBundleCopyPreferredLocalizationsFromArray(localizations: CFArrayRef) -> CFArrayRef;
    }

    /// What `NSBundle.preferredLocalizations[0]` is for a bundle with Electron's localizations.
    pub fn preferred_localization() -> Option<String> {
        let names: Vec<CFString> = super::mac_localizations().iter().map(|name| CFString::new(name)).collect();
        let available = CFArray::from_CFTypes(&names);
        // SAFETY: the array is alive for the call; the answer is ours to release (Copy rule).
        let preferred = unsafe { CFBundleCopyPreferredLocalizationsFromArray(available.as_concrete_TypeRef()) };
        if preferred.is_null() {
            return None;
        }
        // SAFETY: not null, an array of CFStrings, owned by us.
        let preferred: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(preferred) };
        preferred.get(0).map(|name| name.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn resolves_a_locale_to_one_chromium_has() {
        for (given, resolved) in [
            ("en-US", Some("en-US")),
            ("en-GB", Some("en-GB")),
            ("en-CA", Some("en-GB")),
            ("en-AU", Some("en-GB")),
            ("en-PH", Some("en-US")),
            ("en-LR", Some("en-US")),
            ("en", Some("en-US")),
            ("es-ES", Some("es")),
            ("es-MX", Some("es-419")),
            ("es-419", Some("es-419")),
            ("es", Some("es")),
            ("pt-BR", Some("pt-BR")),
            ("pt-PT", Some("pt-PT")),
            ("pt-AO", Some("pt-PT")),
            ("pt", Some("pt-BR")),
            ("zh-CN", Some("zh-CN")),
            ("zh-TW", Some("zh-TW")),
            ("zh-HK", Some("zh-TW")),
            ("zh-MO", Some("zh-TW")),
            ("zh-SG", Some("zh-CN")),
            ("zh-Hant-HK", Some("zh-CN")),
            ("zh", Some("zh-CN")),
            ("de-DE", Some("de")),
            ("de-AT", Some("de")),
            ("fr-CA", Some("fr")),
            ("sr-Latn-RS", Some("sr")),
            ("nb-NO", Some("nb")),
            ("no", Some("nb")),
            ("iw-IL", Some("he")),
            ("tl-PH", Some("fil")),
            ("fil-PH", Some("fil")),
            ("ja-JP", Some("ja")),
            ("ca-ES@valencia", None),
            ("eo", None),
            ("c", None),
            ("und", None),
        ] {
            assert_eq!(check_and_resolve_locale(given).as_deref(), resolved, "{given}");
        }
        assert_eq!(application_locale(&["eo".into(), "c".into()]), "en-US");
        assert_eq!(application_locale(&["eo".into(), "fr-BE".into(), "de".into()]), "fr");
    }

    #[test]
    fn writes_a_locale_name_as_chromium_does() {
        for (name, canonical) in [
            ("en_US.UTF-8", "en-US"),
            ("en-US", "en-US"),
            ("pt_BR", "pt-BR"),
            ("sr_RS@latin", "sr-RS@latin"),
            ("sr-Latn-RS", "sr-Latn-RS"),
            ("zh-hant-tw", "zh-Hant-TW"),
            ("de-DE-phoneb", "de-DE@phoneb"),
            ("es-ES-tradnl", "es-ES@tradnl"),
            ("es-419", "es-419"),
            ("C", "c"),
            ("POSIX", "posix"),
            ("de_DE.ISO-8859-15@euro", "de-DE@euro"),
            ("", "und"),
            ("FR_fr", "fr-FR"),
        ] {
            assert_eq!(canonical_locale(name), canonical, "{name}");
        }
    }

    #[test]
    fn lists_languages_as_glib_does() {
        assert_eq!(glib_language_names(&env_of(&[("LANG", "en_US.UTF-8")]), None), ["en_US.UTF-8", "en_US", "en.UTF-8", "en", "C"]);
        assert_eq!(
            glib_language_names(&env_of(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "de_AT:fr"), ("LC_ALL", "ja_JP")]), None),
            ["de_AT", "de", "fr", "C"]
        );
        assert_eq!(glib_language_names(&env_of(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "pt_BR.UTF-8")]), None)[0], "pt_BR.UTF-8");
        assert_eq!(glib_language_names(&env_of(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "es_MX")]), None), ["es_MX", "es", "C"]);
        assert_eq!(
            glib_language_names(&env_of(&[("LANG", "sr_RS.UTF-8@latin")]), None),
            ["sr_RS.UTF-8@latin", "sr_RS@latin", "sr.UTF-8@latin", "sr@latin", "sr_RS.UTF-8", "sr_RS", "sr.UTF-8", "sr", "C"]
        );
        assert_eq!(glib_language_names(&env_of(&[]), None), ["C", "C"]);
        assert_eq!(glib_language_names(&env_of(&[("LANG", "")]), None), ["C", "C"]);
        let aliases = "# locale.alias\ngerman\t\tde_DE.ISO-8859-1\nfrench: fr_FR.ISO-8859-1\n";
        assert_eq!(
            glib_language_names(&env_of(&[("LANG", "german")]), Some(aliases)),
            ["de_DE.ISO-8859-1", "de_DE", "de.ISO-8859-1", "de", "C"]
        );
    }

    #[test]
    fn linux_takes_the_first_language_chromium_has() {
        let linux = |pairs: &'static [(&'static str, &'static str)]| linux_locale(&env_of(pairs), None);
        assert_eq!(linux(&[("LANG", "en_US.UTF-8")]), "en-US");
        assert_eq!(linux(&[("LANG", "pt_BR.UTF-8")]), "pt-BR");
        assert_eq!(linux(&[("LANG", "pt_PT.UTF-8")]), "pt-PT");
        assert_eq!(linux(&[("LANG", "es_MX.UTF-8")]), "es-419");
        assert_eq!(linux(&[("LANG", "es_ES.UTF-8")]), "es");
        assert_eq!(linux(&[("LANG", "de_AT.UTF-8")]), "de");
        assert_eq!(linux(&[("LANG", "en_GB.UTF-8")]), "en-GB");
        assert_eq!(linux(&[("LANG", "en_AU.UTF-8")]), "en-GB");
        assert_eq!(linux(&[("LANG", "zh_HK.UTF-8")]), "zh-TW");
        assert_eq!(linux(&[("LANG", "sr_RS.UTF-8@latin")]), "sr");
        assert_eq!(linux(&[("LANG", "C")]), "en-US");
        assert_eq!(linux(&[("LANG", "C.UTF-8")]), "en-US");
        assert_eq!(linux(&[("LANG", "POSIX")]), "en-US");
        assert_eq!(linux(&[]), "en-US");
        assert_eq!(linux(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "eo:ja:en")]), "ja");
        assert_eq!(linux(&[("LANG", "eo.UTF-8")]), "en-US");
    }

    #[test]
    fn windows_takes_the_regional_format() {
        assert_eq!(windows_locale(Some("en-US")), "en-US");
        assert_eq!(windows_locale(Some("en-CA")), "en-GB");
        assert_eq!(windows_locale(Some("de-DE")), "de");
        assert_eq!(windows_locale(Some("pt-BR")), "pt-BR");
        assert_eq!(windows_locale(Some("es-MX")), "es-419");
        assert_eq!(windows_locale(Some("es-ES_tradnl")), "en-US");
        assert_eq!(windows_locale(Some("sr-Latn-RS")), "sr");
        assert_eq!(windows_locale(Some("zh-TW")), "zh-TW");
        assert_eq!(windows_locale(Some("eo-001")), "en-US");
        assert_eq!(windows_locale(None), "en-US");
    }

    #[test]
    fn macos_takes_the_bundle_s_preferred_localization() {
        assert_eq!(mac_locale(Some("en")), "en-US");
        assert_eq!(mac_locale(Some("en_GB")), "en-GB");
        assert_eq!(mac_locale(Some("pt_BR")), "pt-BR");
        assert_eq!(mac_locale(Some("es_419")), "es-419");
        assert_eq!(mac_locale(Some("de")), "de");
        assert_eq!(mac_locale(None), "en-US");
        let folders = mac_localizations();
        assert!(folders.contains(&"en".to_string()) && folders.contains(&"zh_CN".to_string()) && !folders.contains(&"en-US".to_string()));
    }

    #[test]
    fn the_locale_list_is_the_installed_electron_s() {
        let locales = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../node_modules/electron/dist/locales");
        let Ok(entries) = std::fs::read_dir(&locales) else {
            eprintln!("skipped: {} is not there", locales.display());
            return;
        };
        let mut found: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.strip_suffix(".pak").map(String::from))
            .collect();
        found.sort();
        let mut listed: Vec<String> = ELECTRON_LOCALES.iter().map(|l| l.to_string()).collect();
        listed.sort();
        assert_eq!(found, listed);
    }
}
