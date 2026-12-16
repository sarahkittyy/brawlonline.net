//! What system.txt reads of the PC on Linux (host/system.rs), read as Node's `os` and V8's `Date`
//! read it, so system.txt's lines keep their form:
//!
//! - `os.cpus()`: libuv 1.46 (`uv_cpu_info`, src/unix/linux.c) counts the `cpuN` lines of
//!   /proc/stat and takes each one's model from /proc/cpuinfo: the text after "model name\t: "
//!   (x86 and most others), "CPU part\t: " on arm64, "Processor\t: " on 32-bit arm. The first CPU's
//!   model is what system.txt writes.
//! - `os.totalmem()`: /proc/meminfo's `MemTotal` (kB) times 1024.
//! - The zone's name in `new Date().toString()`: V8 asks ICU for the zone's long name in English,
//!   standard or daylight ("Eastern Standard Time", "Central European Summer Time"). There is no ICU
//!   here: the common zones' names are CLDR's, below; any other zone is ICU's fallback, the offset
//!   ("GMT+05:45").
//! - The displays: the monitors as GDK gives them (their size in DIPs and their
//!   scale), in GDK's order; the refresh rate is GDK's (mHz). Read on the GTK thread.

use crate::host::system::DisplayLike;

/// `os.cpus()`: the first one's model and how many there are.
pub fn cpus() -> (Option<String>, usize) {
    let stat = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let count = cpu_count(&stat);
    let model = cpu_models(&cpuinfo).into_iter().next();
    // libuv: a CPU with no model line gets "unknown" (the list is filled up to the count); with no
    // CPU line at all `os.cpus()` is empty.
    let model = if count > 0 { Some(model.unwrap_or_else(|| "unknown".to_string())) } else { None };
    (model, count)
}

/// The `cpuN` lines of /proc/stat (not the first, `cpu `, the sum of all).
pub fn cpu_count(stat: &str) -> usize {
    stat.lines()
        .filter(|line| line.starts_with("cpu") && line.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .count()
}

/// The marker of a CPU's model line in /proc/cpuinfo, as libuv's `read_models` has it.
fn model_marker() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "CPU part\t: "
    } else if cfg!(target_arch = "arm") {
        "Processor\t: "
    } else {
        "model name\t: "
    }
}

/// The models of /proc/cpuinfo in order, one per CPU that has one.
pub fn cpu_models(cpuinfo: &str) -> Vec<String> {
    let marker = model_marker();
    cpuinfo.lines().filter_map(|line| line.strip_prefix(marker)).map(|model| model.to_string()).collect()
}

/// `os.totalmem()`.
pub fn total_memory() -> f64 {
    mem_total(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default())
}

/// /proc/meminfo's `MemTotal:` in bytes (0 when it is not there, as libuv answers on failure).
pub fn mem_total(meminfo: &str) -> f64 {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map(|kb| (kb * 1024) as f64)
        .unwrap_or(0.0)
}

/// The zone's long name for now, as `new Date().toString()` ends: "(Eastern Standard Time)".
pub fn zone_name() -> String {
    let zone = ppo_common::js_date::local_zone();
    let (offset_seconds, daylight) = local_offset();
    long_zone_name(zone.name(), daylight).map(str::to_string).unwrap_or_else(|| gmt_offset_name(offset_seconds))
}

/// libc's offset from UTC now and whether it is daylight time (`localtime_r`, which reads TZ and
/// /etc/localtime as V8's own zone does).
fn local_offset() -> (i64, bool) {
    // SAFETY: `time` and `localtime_r` with values of this function.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return (0, false);
        }
        (tm.tm_gmtoff, tm.tm_isdst > 0)
    }
}

/// ICU's name for a zone it has no long name for: "GMT", or the offset as "GMT+05:45".
pub fn gmt_offset_name(offset_seconds: i64) -> String {
    if offset_seconds == 0 {
        return "GMT".to_string();
    }
    let sign = if offset_seconds < 0 { '-' } else { '+' };
    let minutes = offset_seconds.abs() / 60;
    format!("GMT{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// CLDR's English long names (standard, daylight) of the metazones of common zones. A zone with no
/// daylight time has its one name for both.
pub fn long_zone_name(zone: &str, daylight: bool) -> Option<&'static str> {
    const US_EASTERN: (&str, &str) = ("Eastern Standard Time", "Eastern Daylight Time");
    const US_CENTRAL: (&str, &str) = ("Central Standard Time", "Central Daylight Time");
    const US_MOUNTAIN: (&str, &str) = ("Mountain Standard Time", "Mountain Daylight Time");
    const US_PACIFIC: (&str, &str) = ("Pacific Standard Time", "Pacific Daylight Time");
    const ALASKA: (&str, &str) = ("Alaska Standard Time", "Alaska Daylight Time");
    const HAWAII: (&str, &str) = ("Hawaii-Aleutian Standard Time", "Hawaii-Aleutian Daylight Time");
    const ATLANTIC: (&str, &str) = ("Atlantic Standard Time", "Atlantic Daylight Time");
    const NEWFOUNDLAND: (&str, &str) = ("Newfoundland Standard Time", "Newfoundland Daylight Time");
    const MEXICO_PACIFIC: (&str, &str) = ("Mexican Pacific Standard Time", "Mexican Pacific Daylight Time");
    const BRASILIA: (&str, &str) = ("Brasilia Standard Time", "Brasilia Summer Time");
    const ARGENTINA: (&str, &str) = ("Argentina Standard Time", "Argentina Summer Time");
    const CHILE: (&str, &str) = ("Chile Standard Time", "Chile Summer Time");
    const COLOMBIA: (&str, &str) = ("Colombia Standard Time", "Colombia Summer Time");
    const PERU: (&str, &str) = ("Peru Standard Time", "Peru Summer Time");
    const VENEZUELA: (&str, &str) = ("Venezuela Time", "Venezuela Time");
    const GMT: (&str, &str) = ("Greenwich Mean Time", "Greenwich Mean Time");
    const UK: (&str, &str) = ("Greenwich Mean Time", "British Summer Time");
    const IRELAND: (&str, &str) = ("Greenwich Mean Time", "Irish Standard Time");
    const WESTERN_EUROPE: (&str, &str) = ("Western European Standard Time", "Western European Summer Time");
    const CENTRAL_EUROPE: (&str, &str) = ("Central European Standard Time", "Central European Summer Time");
    const EASTERN_EUROPE: (&str, &str) = ("Eastern European Standard Time", "Eastern European Summer Time");
    const MOSCOW: (&str, &str) = ("Moscow Standard Time", "Moscow Summer Time");
    const TURKEY: (&str, &str) = ("GMT+03:00", "GMT+03:00");
    const GULF: (&str, &str) = ("Gulf Standard Time", "Gulf Standard Time");
    const INDIA: (&str, &str) = ("India Standard Time", "India Standard Time");
    const CHINA: (&str, &str) = ("China Standard Time", "China Daylight Time");
    const HONG_KONG: (&str, &str) = ("Hong Kong Standard Time", "Hong Kong Summer Time");
    const TAIPEI: (&str, &str) = ("Taipei Standard Time", "Taipei Daylight Time");
    const JAPAN: (&str, &str) = ("Japan Standard Time", "Japan Daylight Time");
    const KOREA: (&str, &str) = ("Korean Standard Time", "Korean Daylight Time");
    const SINGAPORE: (&str, &str) = ("Singapore Standard Time", "Singapore Standard Time");
    const PHILIPPINE: (&str, &str) = ("Philippine Standard Time", "Philippine Summer Time");
    const INDOCHINA: (&str, &str) = ("Indochina Time", "Indochina Time");
    const WESTERN_INDONESIA: (&str, &str) = ("Western Indonesia Time", "Western Indonesia Time");
    const AUSTRALIA_EASTERN: (&str, &str) = ("Australian Eastern Standard Time", "Australian Eastern Daylight Time");
    const AUSTRALIA_CENTRAL: (&str, &str) = ("Australian Central Standard Time", "Australian Central Daylight Time");
    const AUSTRALIA_WESTERN: (&str, &str) = ("Australian Western Standard Time", "Australian Western Daylight Time");
    const NEW_ZEALAND: (&str, &str) = ("New Zealand Standard Time", "New Zealand Daylight Time");
    const SOUTH_AFRICA: (&str, &str) = ("South Africa Standard Time", "South Africa Standard Time");
    const EAST_AFRICA: (&str, &str) = ("East Africa Time", "East Africa Time");
    const WEST_AFRICA: (&str, &str) = ("West Africa Standard Time", "West Africa Summer Time");
    const ISRAEL: (&str, &str) = ("Israel Standard Time", "Israel Daylight Time");
    const ARABIAN: (&str, &str) = ("Arabian Standard Time", "Arabian Daylight Time");
    const PAKISTAN: (&str, &str) = ("Pakistan Standard Time", "Pakistan Summer Time");
    const IRAN: (&str, &str) = ("Iran Standard Time", "Iran Daylight Time");
    let names = match zone {
        "UTC" | "Etc/UTC" | "Etc/Universal" | "Universal" | "Zulu" | "Etc/Zulu" => ("Coordinated Universal Time", "Coordinated Universal Time"),
        "GMT" | "Etc/GMT" | "Etc/Greenwich" | "Greenwich" | "Africa/Abidjan" | "Atlantic/Reykjavik" | "Africa/Accra" | "Africa/Dakar" => GMT,
        "America/New_York" | "America/Detroit" | "America/Toronto" | "America/Indiana/Indianapolis" | "America/Kentucky/Louisville" | "America/Nassau" | "US/Eastern" | "EST5EDT" | "America/Montreal" => US_EASTERN,
        "America/Chicago" | "America/Winnipeg" | "America/Indiana/Knox" | "America/Menominee" | "US/Central" | "CST6CDT" | "America/Mexico_City" | "America/Monterrey" | "America/Guatemala" | "America/Costa_Rica" | "America/El_Salvador" | "America/Regina" => US_CENTRAL,
        "America/Denver" | "America/Boise" | "America/Edmonton" | "America/Phoenix" | "US/Mountain" | "US/Arizona" | "MST7MDT" => US_MOUNTAIN,
        "America/Los_Angeles" | "America/Vancouver" | "America/Tijuana" | "US/Pacific" | "PST8PDT" => US_PACIFIC,
        "America/Anchorage" | "America/Juneau" | "US/Alaska" => ALASKA,
        "Pacific/Honolulu" | "America/Adak" | "US/Hawaii" => HAWAII,
        "America/Halifax" | "America/Puerto_Rico" | "America/Santo_Domingo" | "Atlantic/Bermuda" | "America/Moncton" => ATLANTIC,
        "America/St_Johns" => NEWFOUNDLAND,
        "America/Mazatlan" | "America/Hermosillo" => MEXICO_PACIFIC,
        "America/Sao_Paulo" | "America/Fortaleza" | "America/Recife" | "America/Bahia" | "America/Belem" => BRASILIA,
        "America/Argentina/Buenos_Aires" | "America/Buenos_Aires" | "America/Argentina/Cordoba" => ARGENTINA,
        "America/Santiago" => CHILE,
        "America/Bogota" => COLOMBIA,
        "America/Lima" => PERU,
        "America/Caracas" => VENEZUELA,
        "Europe/London" | "Europe/Guernsey" | "Europe/Jersey" | "Europe/Isle_of_Man" => UK,
        "Europe/Dublin" => IRELAND,
        "Europe/Lisbon" | "Atlantic/Canary" | "Atlantic/Madeira" | "Atlantic/Faroe" => WESTERN_EUROPE,
        "Europe/Berlin" | "Europe/Paris" | "Europe/Madrid" | "Europe/Rome" | "Europe/Amsterdam" | "Europe/Brussels" | "Europe/Vienna"
        | "Europe/Zurich" | "Europe/Stockholm" | "Europe/Oslo" | "Europe/Copenhagen" | "Europe/Warsaw" | "Europe/Prague" | "Europe/Budapest"
        | "Europe/Belgrade" | "Europe/Zagreb" | "Europe/Ljubljana" | "Europe/Bratislava" | "Europe/Luxembourg" | "Europe/Monaco"
        | "Europe/Malta" | "Europe/Andorra" | "Europe/Tirane" | "Europe/Sarajevo" | "Europe/Skopje" | "Europe/Podgorica" | "CET"
        | "Africa/Lagos_CET" | "Arctic/Longyearbyen" | "Africa/Ceuta" | "Africa/Tunis" | "Africa/Algiers" => CENTRAL_EUROPE,
        "Europe/Helsinki" | "Europe/Athens" | "Europe/Bucharest" | "Europe/Sofia" | "Europe/Kiev" | "Europe/Kyiv" | "Europe/Riga"
        | "Europe/Tallinn" | "Europe/Vilnius" | "Europe/Chisinau" | "Asia/Beirut" | "Asia/Nicosia" | "Africa/Cairo" | "EET" => EASTERN_EUROPE,
        "Europe/Moscow" | "Europe/Simferopol" | "Europe/Minsk" => MOSCOW,
        "Europe/Istanbul" | "Asia/Istanbul" => TURKEY,
        "Asia/Dubai" | "Asia/Muscat" => GULF,
        "Asia/Kolkata" | "Asia/Calcutta" => INDIA,
        "Asia/Shanghai" | "Asia/Chongqing" | "Asia/Harbin" | "Asia/Macau" | "PRC" => CHINA,
        "Asia/Hong_Kong" => HONG_KONG,
        "Asia/Taipei" => TAIPEI,
        "Asia/Tokyo" | "Japan" => JAPAN,
        "Asia/Seoul" | "ROK" => KOREA,
        "Asia/Singapore" | "Asia/Kuala_Lumpur" => SINGAPORE,
        "Asia/Manila" => PHILIPPINE,
        "Asia/Bangkok" | "Asia/Ho_Chi_Minh" | "Asia/Saigon" | "Asia/Phnom_Penh" | "Asia/Vientiane" => INDOCHINA,
        "Asia/Jakarta" | "Asia/Pontianak" => WESTERN_INDONESIA,
        "Australia/Sydney" | "Australia/Melbourne" | "Australia/Brisbane" | "Australia/Hobart" | "Australia/Canberra" | "Australia/Lindeman" => AUSTRALIA_EASTERN,
        "Australia/Adelaide" | "Australia/Darwin" | "Australia/Broken_Hill" => AUSTRALIA_CENTRAL,
        "Australia/Perth" => AUSTRALIA_WESTERN,
        "Pacific/Auckland" | "NZ" => NEW_ZEALAND,
        "Africa/Johannesburg" | "Africa/Maseru" | "Africa/Mbabane" => SOUTH_AFRICA,
        "Africa/Nairobi" | "Africa/Addis_Ababa" | "Africa/Dar_es_Salaam" | "Africa/Kampala" => EAST_AFRICA,
        "Africa/Lagos" | "Africa/Kinshasa" | "Africa/Luanda" | "Africa/Douala" => WEST_AFRICA,
        "Asia/Jerusalem" | "Asia/Tel_Aviv" | "Israel" => ISRAEL,
        "Asia/Riyadh" | "Asia/Baghdad" | "Asia/Kuwait" | "Asia/Qatar" | "Asia/Bahrain" | "Asia/Aden" => ARABIAN,
        "Asia/Karachi" => PAKISTAN,
        "Asia/Tehran" | "Iran" => IRAN,
        _ => return None,
    };
    Some(if daylight { names.1 } else { names.0 })
}

/// Every display, and the display of the window: GDK's monitors, on the GTK thread.
/// `window` is not used: the window's display is the one under its middle (GDK's
/// `get_monitor_at_window` of the first visible window), found on the GTK thread.
pub fn displays(_window: Option<isize>) -> Option<(Vec<DisplayLike>, Option<DisplayLike>)> {
    super::on_gtk_thread(|| {
        use gtk::prelude::*;
        let display = gtk::gdk::Display::default()?;
        let monitor_like = |monitor: &gtk::gdk::Monitor| {
            let geometry = monitor.geometry();
            let rate = monitor.refresh_rate();
            let id = monitor
                .model()
                .map(|model| model.to_string())
                .unwrap_or_default()
                .bytes()
                .fold(2_166_136_261u32, |h, c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
            DisplayLike {
                id: f64::from(id),
                width: f64::from(geometry.width()),
                height: f64::from(geometry.height()),
                scale_factor: f64::from(monitor.scale_factor()),
                display_frequency: (rate > 0).then(|| (f64::from(rate) / 1000.0).round()),
            }
        };
        let all: Vec<DisplayLike> = (0..display.n_monitors()).filter_map(|i| display.monitor(i)).map(|m| monitor_like(&m)).collect();
        let own = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
            .find(|window| window.is_visible())
            .and_then(|window| window.window())
            .and_then(|gdk_window| display.monitor_at_window(&gdk_window))
            .map(|monitor| monitor_like(&monitor));
        Some((all, own))
    })
    .flatten()
}

/// The WebKitGTK version, system.txt's web view version.
pub fn webkit_version() -> String {
    // SAFETY: webkit_get_*_version read constants of the library and may be called from any thread.
    let (major, minor, micro) = unsafe { (webkit2gtk::ffi::webkit_get_major_version(), webkit2gtk::ffi::webkit_get_minor_version(), webkit2gtk::ffi::webkit_get_micro_version()) };
    // The AppImage's copy (the system has none) is named as such.
    let copy = if super::webkit_bundle().is_some() { " (the AppImage's)" } else { "" };
    format!("WebKitGTK {major}.{minor}.{micro}{copy}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libuv_counts_the_cpu_lines_of_proc_stat() {
        let stat = "cpu  1 2 3\ncpu0 1 2 3\ncpu1 1 2 3\ncpu12 4 5 6\nintr 1\nctxt 2\n";
        assert_eq!(cpu_count(stat), 3);
    }

    #[test]
    fn the_model_is_the_marked_line_s_rest() {
        let info = "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 9800X3D 8-Core Processor           \n\nprocessor\t: 1\nmodel name\t: Second\n";
        if cfg!(any(target_arch = "x86_64", target_arch = "x86")) {
            assert_eq!(cpu_models(info), vec!["AMD Ryzen 7 9800X3D 8-Core Processor           ".to_string(), "Second".to_string()]);
        }
    }

    #[test]
    fn total_memory_is_mem_total_in_bytes() {
        assert_eq!(mem_total("MemTotal:       32763420 kB\nMemFree:  1 kB\n"), 32_763_420.0 * 1024.0);
        assert_eq!(mem_total(""), 0.0);
    }

    #[test]
    fn zones_are_named_as_icu_names_them() {
        assert_eq!(long_zone_name("America/New_York", false), Some("Eastern Standard Time"));
        assert_eq!(long_zone_name("America/New_York", true), Some("Eastern Daylight Time"));
        assert_eq!(long_zone_name("Europe/Berlin", true), Some("Central European Summer Time"));
        assert_eq!(long_zone_name("Asia/Kathmandu", false), None);
        assert_eq!(gmt_offset_name(5 * 3600 + 45 * 60), "GMT+05:45");
        assert_eq!(gmt_offset_name(-3 * 3600 - 30 * 60), "GMT-03:30");
        assert_eq!(gmt_offset_name(0), "GMT");
    }
}
