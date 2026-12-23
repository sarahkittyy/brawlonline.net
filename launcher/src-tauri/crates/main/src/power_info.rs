//! What holds a PC's speed back, for system.txt in bug reports.
//!
//! Windows (bug report #981, launcher 0.2.64, a Ryzen 9 5900HS laptop: after hours at 60 FPS every game ran at
//! exactly 30, in slow motion, and the boots took three times as long; nothing in the zip said whether the
//! laptop had been unplugged): the CPU's clocks, the charger, the battery and the battery saver.
//!
//! Linux, for system.txt in bug reports (bug report #814, launcher 0.2.58,
//! ROG Ally Z1 on SteamOS: EmissaryRecomp ran at about half speed, its game thread, GX thread and Mesa's
//! shader compiles all about four times slower than on a Steam Deck, which a CPU and GPU held at low
//! clocks explains; nothing in the zip said whether Steam's TDP or clock limits, a power profile or the
//! battery did it).
//!
//! The line is read when the report is made: the limits (Steam's Performance settings for the running
//! app, the power profile, the charger) are what the game had, the clocks "now" only what the PC ran
//! at that moment.

use ppo_common::js::{math_round, number_to_string};

/// Where sysfs is.
const CPU: &str = "/sys/devices/system/cpu";
const POWER_SUPPLY: &str = "/sys/class/power_supply";
const DRM: &str = "/sys/class/drm";
const PLATFORM_PROFILE: &str = "/sys/firmware/acpi/platform_profile";

/// A sysfs file's text, trimmed; `None` when it can't be read or is empty.
pub fn read_sys_file(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|text| text.trim().to_string()).filter(|text| !text.is_empty())
}

/// A folder's entry names, sorted; empty when it can't be read.
pub fn list_sys_folder(path: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .map(|entries| entries.filter_map(|entry| entry.ok()).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// The Power line of system.txt on this PC (Linux).
pub fn linux_power_line() -> String {
    describe_linux_power(&read_sys_file, &list_sys_folder)
}

/// `name` is `prefix` and then digits only (cpu0, card1).
fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// The number in a sysfs value.
fn number(text: Option<String>) -> Option<f64> {
    text.and_then(|text| text.trim().parse::<f64>().ok())
}

/// kHz to "1234 MHz"'s number.
fn mhz(khz: f64) -> String {
    number_to_string(math_round(khz / 1000.0))
}

/// µW to W, one decimal at most.
fn watts(microwatts: f64) -> String {
    number_to_string(math_round(microwatts / 100_000.0) / 10.0)
}

/// CPU: clocks now and their limit, the frequency driver and its governor and energy preference, boost.
fn describe_cpu(read: &dyn Fn(&str) -> Option<String>, list: &dyn Fn(&str) -> Vec<String>) -> String {
    let cpus: Vec<String> = list(CPU).into_iter().filter(|name| numbered(name, "cpu")).collect();
    let freq = |cpu: &str, file: &str| number(read(&format!("{CPU}/{cpu}/cpufreq/{file}")));
    let now: Vec<f64> = cpus.iter().filter_map(|cpu| freq(cpu, "scaling_cur_freq")).collect();
    let limit = cpus.iter().filter_map(|cpu| freq(cpu, "scaling_max_freq")).reduce(f64::min);
    let top = cpus.iter().filter_map(|cpu| freq(cpu, "cpuinfo_max_freq")).reduce(f64::max);
    let mut parts = Vec::new();
    if !now.is_empty() {
        let average = now.iter().sum::<f64>() / now.len() as f64;
        let fastest = now.iter().copied().fold(0.0, f64::max);
        parts.push(format!("now {} MHz average, {} MHz fastest", mhz(average), mhz(fastest)));
    }
    match (limit, top) {
        (Some(limit), Some(top)) => parts.push(format!("limit {} of {} MHz", mhz(limit), mhz(top))),
        (Some(limit), None) => parts.push(format!("limit {} MHz", mhz(limit))),
        _ => {}
    }
    let first = cpus.first().map(String::as_str).unwrap_or("cpu0");
    let setting = |file: &str| read(&format!("{CPU}/{first}/cpufreq/{file}"));
    if let Some(driver) = setting("scaling_driver") {
        let governor = setting("scaling_governor").map(|g| format!(" {g}")).unwrap_or_default();
        parts.push(format!("{driver}{governor}"));
    }
    if let Some(preference) = setting("energy_performance_preference") {
        parts.push(format!("EPP {preference}"));
    }
    // amd-pstate and acpi-cpufreq: 0 keeps every core at its base clock.
    if read(&format!("{CPU}/cpufreq/boost")).as_deref() == Some("0") {
        parts.push("boost off".to_string());
    }
    if parts.is_empty() { "CPU clocks unknown".to_string() } else { format!("CPU {}", parts.join(", ")) }
}

/// Charger and battery; a controller's or mouse's battery (scope Device) is not the PC's.
fn describe_supply(read: &dyn Fn(&str) -> Option<String>, list: &dyn Fn(&str) -> Vec<String>) -> Option<String> {
    let mut plugged = None;
    let mut battery = None;
    for name in list(POWER_SUPPLY) {
        let file = |f: &str| read(&format!("{POWER_SUPPLY}/{name}/{f}"));
        if file("scope").as_deref() == Some("Device") {
            continue;
        }
        match file("type").as_deref() {
            Some("Battery") if battery.is_none() => {
                let capacity = file("capacity").map(|c| format!(" {c} %")).unwrap_or_default();
                let status = file("status").map(|s| format!(" {}", s.to_lowercase())).unwrap_or_default();
                battery = Some(format!("battery{capacity}{status}"));
            }
            // A USB-C charger is "USB" (the ROG Ally's, the Steam Deck's).
            Some("Mains") | Some("USB") => {
                if let Some(online) = file("online") {
                    plugged = Some(plugged.unwrap_or(false) || online == "1");
                }
            }
            _ => {}
        }
    }
    let plugged = plugged.map(|on| if on { "plugged in" } else { "not plugged in" }.to_string());
    let parts: Vec<String> = [plugged, battery].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// The clock marked as the current one in amdgpu's pp_dpm_sclk ("1: 1600Mhz *"), and the highest listed.
fn sclk(text: &str) -> (Option<f64>, Option<f64>) {
    let value = |line: &str| {
        let word = line.split_whitespace().nth(1)?;
        word.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<f64>().ok()
    };
    let now = text.lines().find(|line| line.trim_end().ends_with('*')).and_then(value);
    let top = text.lines().filter_map(value).reduce(f64::max);
    (now, top)
}

/// Each AMD GPU (amdgpu): its performance level (Steam's Manual GPU clock = manual), power cap (Steam's TDP limit) and clock.
fn describe_gpus(read: &dyn Fn(&str) -> Option<String>, list: &dyn Fn(&str) -> Vec<String>) -> Vec<String> {
    let mut gpus = Vec::new();
    for card in list(DRM).into_iter().filter(|name| numbered(name, "card")) {
        let device = format!("{DRM}/{card}/device");
        let Some(level) = read(&format!("{device}/power_dpm_force_performance_level")) else { continue };
        let mut parts = vec![format!("performance level {level}")];
        if let Some(hwmon) = list(&format!("{device}/hwmon")).into_iter().find(|name| numbered(name, "hwmon")) {
            let value = |file: &str| number(read(&format!("{device}/hwmon/{hwmon}/{file}")));
            match (value("power1_cap"), value("power1_cap_max")) {
                (Some(cap), Some(max)) => parts.push(format!("power cap {} of {} W", watts(cap), watts(max))),
                (Some(cap), None) => parts.push(format!("power cap {} W", watts(cap))),
                _ => {}
            }
        }
        if let Some(text) = read(&format!("{device}/pp_dpm_sclk")) {
            match sclk(&text) {
                (Some(now), Some(top)) => parts.push(format!("clock now {} of {} MHz", number_to_string(now), number_to_string(top))),
                (None, Some(top)) => parts.push(format!("clock up to {} MHz", number_to_string(top))),
                _ => {}
            }
        }
        gpus.push(format!("GPU {card} {}", parts.join(", ")));
    }
    gpus
}

/// On one line: the CPU's clocks and limits, the ACPI platform profile, charger and battery, each AMD GPU's.
pub fn describe_linux_power(read: &dyn Fn(&str) -> Option<String>, list: &dyn Fn(&str) -> Vec<String>) -> String {
    let mut parts = vec![describe_cpu(read, list)];
    if let Some(profile) = read(PLATFORM_PROFILE) {
        parts.push(format!("platform profile {profile}"));
    }
    parts.extend(describe_supply(read, list));
    parts.extend(describe_gpus(read, list));
    parts.join("; ")
}

/// What Windows says of the PC's power: `GetSystemPowerStatus` and, for each CPU thread,
/// `CallNtPowerInformation(ProcessorInformation)`'s clocks (now, limit, highest) in MHz.
#[derive(Debug, Default, Clone)]
pub struct WindowsPower {
    /// `ACLineStatus`: 0 on battery, 1 plugged in, 255 unknown.
    pub ac_line: u8,
    /// `BatteryFlag`: 8 charging, 128 no battery, 255 unknown.
    pub battery_flag: u8,
    /// `BatteryLifePercent`: 255 unknown.
    pub battery_percent: u8,
    /// `SystemStatusFlag`: 1 with the battery saver on.
    pub battery_saver: u8,
    pub clocks: Vec<(u32, u32, u32)>,
}

/// On one line, as [`describe_linux_power`]'s.
pub fn describe_windows_power(power: Option<&WindowsPower>) -> String {
    let Some(power) = power else { return "unknown".to_string() };
    let mut parts = Vec::new();
    let now = power.clocks.iter().map(|c| c.0).max().unwrap_or(0);
    let limit = power.clocks.iter().map(|c| c.1).max().unwrap_or(0);
    let top = power.clocks.iter().map(|c| c.2).max().unwrap_or(0);
    parts.push(if top == 0 { "CPU clocks unknown".to_string() } else { format!("CPU now {now} MHz fastest, limit {limit} of {top} MHz") });
    match power.ac_line {
        0 => parts.push("not plugged in".to_string()),
        1 => parts.push("plugged in".to_string()),
        _ => {}
    }
    if power.battery_flag == 255 {
        parts.push("battery unknown".to_string());
    } else if power.battery_flag & 128 != 0 {
        parts.push("no battery".to_string());
    } else {
        let percent = if power.battery_percent <= 100 { format!(" {} %", power.battery_percent) } else { String::new() };
        let charging = if power.battery_flag & 8 != 0 { " charging" } else { "" };
        parts.push(format!("battery{percent}{charging}"));
    }
    if power.battery_saver == 1 {
        parts.push("battery saver on".to_string());
    }
    parts.join("; ")
}

/// The Power line of system.txt on this PC (Windows).
#[cfg(windows)]
pub fn windows_power_line() -> String {
    describe_windows_power(read_windows_power().as_ref())
}

#[cfg(windows)]
fn read_windows_power() -> Option<WindowsPower> {
    use windows_sys::Win32::System::Power::{CallNtPowerInformation, GetSystemPowerStatus, ProcessorInformation, SYSTEM_POWER_STATUS};

    // SAFETY: a plain struct of numbers the call fills.
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return None;
    }
    // PROCESSOR_POWER_INFORMATION for each thread of this processor group (64 at most): Number, MaxMhz,
    // CurrentMhz, MhzLimit, MaxIdleState, CurrentIdleState. Those past the PC's threads stay 0.
    let mut info = [[0u32; 6]; 64];
    // SAFETY: `info` has room for the bytes given.
    let result = unsafe {
        CallNtPowerInformation(ProcessorInformation, std::ptr::null(), 0, info.as_mut_ptr().cast(), std::mem::size_of_val(&info) as u32)
    };
    let clocks = if result == 0 { info.iter().filter(|cpu| cpu[1] != 0).map(|cpu| (cpu[2], cpu[3], cpu[1])).collect() } else { Vec::new() };
    Some(WindowsPower {
        ac_line: status.ACLineStatus,
        battery_flag: status.BatteryFlag,
        battery_percent: status.BatteryLifePercent,
        battery_saver: status.SystemStatusFlag,
        clocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_laptop_on_battery() {
        let laptop = WindowsPower { ac_line: 0, battery_flag: 0, battery_percent: 57, battery_saver: 1, clocks: vec![(1400, 2000, 3300), (1600, 2000, 3300)] };
        assert_eq!(
            describe_windows_power(Some(&laptop)),
            "CPU now 1600 MHz fastest, limit 2000 of 3300 MHz; not plugged in; battery 57 %; battery saver on"
        );
        let charging = WindowsPower { ac_line: 1, battery_flag: 8, battery_saver: 0, clocks: Vec::new(), ..laptop };
        assert_eq!(describe_windows_power(Some(&charging)), "CPU clocks unknown; plugged in; battery 57 % charging");
    }

    #[test]
    fn a_windows_desktop() {
        let desktop = WindowsPower { ac_line: 1, battery_flag: 128, battery_percent: 255, battery_saver: 0, clocks: vec![(4200, 4200, 4200)] };
        assert_eq!(describe_windows_power(Some(&desktop)), "CPU now 4200 MHz fastest, limit 4200 of 4200 MHz; plugged in; no battery");
        assert_eq!(describe_windows_power(None), "unknown");
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_is_read() {
        let line = windows_power_line();
        println!("{line}");
        assert!(line.starts_with("CPU now "), "{line}");
    }
    use std::collections::BTreeMap;

    /// A sysfs of files and their texts; a folder lists the names under it.
    fn fake(files: &[(&str, &str)]) -> (impl Fn(&str) -> Option<String>, impl Fn(&str) -> Vec<String>) {
        let files: BTreeMap<String, String> = files.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect();
        let listed = files.clone();
        let read = move |path: &str| files.get(path).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        let list = move |path: &str| {
            let prefix = format!("{path}/");
            let mut names: Vec<String> =
                listed.keys().filter_map(|p| p.strip_prefix(&prefix)).map(|rest| rest.split('/').next().unwrap().to_string()).collect();
            names.dedup();
            names
        };
        (read, list)
    }

    #[test]
    fn a_handheld_held_at_low_clocks_on_battery() {
        let (read, list) = fake(&[
            ("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "1597000\n"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/scaling_max_freq", "1600000\n"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "4900000\n"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver", "amd-pstate-epp\n"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor", "powersave\n"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference", "power\n"),
            ("/sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq", "1203000\n"),
            ("/sys/devices/system/cpu/cpu1/cpufreq/scaling_max_freq", "1600000\n"),
            ("/sys/devices/system/cpu/cpu1/cpufreq/cpuinfo_max_freq", "3300000\n"),
            ("/sys/devices/system/cpu/cpufreq/boost", "0\n"),
            ("/sys/devices/system/cpu/cpuidle/current_driver", "acpi_idle\n"),
            ("/sys/firmware/acpi/platform_profile", "low-power\n"),
            ("/sys/class/power_supply/ACAD/type", "Mains\n"),
            ("/sys/class/power_supply/ACAD/online", "0\n"),
            ("/sys/class/power_supply/BAT0/type", "Battery\n"),
            ("/sys/class/power_supply/BAT0/capacity", "64\n"),
            ("/sys/class/power_supply/BAT0/status", "Discharging\n"),
            ("/sys/class/power_supply/hid-pad-battery/type", "Battery\n"),
            ("/sys/class/power_supply/hid-pad-battery/scope", "Device\n"),
            ("/sys/class/power_supply/hid-pad-battery/capacity", "5\n"),
            ("/sys/class/drm/card1/device/power_dpm_force_performance_level", "manual\n"),
            ("/sys/class/drm/card1/device/hwmon/hwmon4/power1_cap", "8000000\n"),
            ("/sys/class/drm/card1/device/hwmon/hwmon4/power1_cap_max", "30000000\n"),
            ("/sys/class/drm/card1/device/pp_dpm_sclk", "0: 800Mhz *\n1: 1600Mhz\n2: 2800Mhz\n"),
            ("/sys/class/drm/card1-eDP-1/status", "connected\n"),
        ]);
        assert_eq!(
            describe_linux_power(&read, &list),
            "CPU now 1400 MHz average, 1597 MHz fastest, limit 1600 of 4900 MHz, amd-pstate-epp powersave, EPP power, boost off; \
             platform profile low-power; not plugged in, battery 64 % discharging; \
             GPU card1 performance level manual, power cap 8 of 30 W, clock now 800 of 2800 MHz"
        );
    }

    #[test]
    fn a_desktop_with_a_charger_and_no_amd_gpu() {
        let (read, list) = fake(&[
            ("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "4500000"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/scaling_max_freq", "5000000"),
            ("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "5000000"),
            ("/sys/class/power_supply/ucsi-source-psy-USBC000:001/type", "USB"),
            ("/sys/class/power_supply/ucsi-source-psy-USBC000:001/online", "1"),
            ("/sys/class/power_supply/ACAD/type", "Mains"),
            ("/sys/class/power_supply/ACAD/online", "0"),
            ("/sys/class/drm/card0/device/vendor", "0x10de"),
        ]);
        assert_eq!(describe_linux_power(&read, &list), "CPU now 4500 MHz average, 4500 MHz fastest, limit 5000 of 5000 MHz; plugged in");
    }

    #[test]
    fn nothing_readable() {
        let (read, list) = fake(&[]);
        assert_eq!(describe_linux_power(&read, &list), "CPU clocks unknown");
    }

    #[test]
    fn power_caps_with_a_decimal() {
        assert_eq!(watts(15_000_000.0), "15");
        assert_eq!(watts(7_250_000.0), "7.3");
        assert_eq!(sclk("0: 200Mhz\n1: 1100Mhz *\n2: 1600Mhz"), (Some(1100.0), Some(1600.0)));
    }
}
