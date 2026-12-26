//! How the launcher's window is drawn, for system.txt in bug reports (bug
//! report #626, launcher 0.2.45, Linux under Hyprland: the window lagged and the report could not
//! say whether Chromium drew it on the GPU, on Wayland or X11, or at what scale).

use ppo_common::js::{math_round, number_to_string};
use serde_json::Value;
use std::cmp::Ordering;

/// The printable ASCII characters in the order `localeCompare` has them (ICU's root collation):
/// white space, punctuation and symbols, digits, letters with the small one first.
const COLLATION_ORDER: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789aAbBcCdDeEfFgGhHiIjJkKlLmMnNoOpPqQrRsStTuUvVwWxXyYzZ";

/// A character's place: (its primary weight, its case), or `None` for one outside the table.
fn weight(c: char) -> Option<(usize, usize)> {
    if c == ' ' {
        return Some((0, 0));
    }
    let index = COLLATION_ORDER.find(c)? + 1;
    let letters = COLLATION_ORDER.find('a').expect("in the table") + 1;
    Some(if index >= letters { (letters + (index - letters) / 2, (index - letters) % 2) } else { (index, 0) })
}

/// `a.localeCompare(b)` for the names Chromium gives its GPU features (ASCII): by letter first,
/// then by case. A character outside ASCII sorts after them, by its code.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    let key = |s: &str| -> Vec<(usize, u32, usize)> {
        s.chars()
            .map(|c| match weight(c) {
                Some((primary, case)) => (primary, 0, case),
                None => (usize::MAX, c as u32, 0),
            })
            .collect()
    };
    let (ka, kb) = (key(a), key(b));
    let primary = |k: &[(usize, u32, usize)]| k.iter().map(|(p, c, _)| (*p, *c)).collect::<Vec<_>>();
    primary(&ka).cmp(&primary(&kb)).then_with(|| {
        let case = |k: &[(usize, u32, usize)]| k.iter().map(|(_, _, t)| *t).collect::<Vec<_>>();
        case(&ka).cmp(&case(&kb))
    })
}

/// `String(value)` of a value that came as JSON.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { js_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// Chromium's GPU feature status (app.getGPUFeatureStatus()) on one line: `gpu_compositing enabled, ...`.
/// `None`: null or undefined.
pub fn describe_gpu_status(status: Option<&Value>) -> String {
    let mut entries: Vec<(String, String)> = match status {
        Some(Value::Object(map)) => map.iter().map(|(key, value)| (key.clone(), js_string(value))).collect(),
        Some(Value::Array(items)) => items.iter().enumerate().map(|(i, value)| (i.to_string(), js_string(value))).collect(),
        Some(Value::String(text)) => text.encode_utf16().enumerate().map(|(i, unit)| (i.to_string(), String::from_utf16_lossy(&[unit]))).collect(),
        _ => Vec::new(),
    };
    if entries.is_empty() {
        return "unknown".to_string();
    }
    entries.sort_by(|(a, _), (b, _)| locale_compare(a, b));
    entries.into_iter().map(|(key, value)| format!("{key} {value}")).collect::<Vec<_>>().join(", ")
}

/// On Linux, what the window is shown through: the session and desktop, and the Chromium switches and the variable
/// (ELECTRON_OZONE_PLATFORM_HINT) that pick Wayland or X11 for a Chromium-based window.
pub fn describe_display_session(env: &dyn Fn(&str) -> Option<String>, switch_value: &dyn Fn(&str) -> String) -> String {
    let or = |v: Option<String>| v.filter(|v| !v.is_empty()).unwrap_or_else(|| "-".to_string());
    let set = |name: &str| if env(name).is_some_and(|v| !v.is_empty()) { "set" } else { "unset" };
    [
        format!("session {}", or(env("XDG_SESSION_TYPE"))),
        format!("desktop {}", or(env("XDG_CURRENT_DESKTOP"))),
        format!("WAYLAND_DISPLAY {}", set("WAYLAND_DISPLAY")),
        format!("DISPLAY {}", set("DISPLAY")),
        format!("--ozone-platform {}", or(Some(switch_value("ozone-platform")))),
        format!("--ozone-platform-hint {}", or(Some(switch_value("ozone-platform-hint")))),
        format!("ELECTRON_OZONE_PLATFORM_HINT {}", or(env("ELECTRON_OZONE_PLATFORM_HINT"))),
    ]
    .join(", ")
}

/// The variables that choose a program's graphics driver on Linux.
const GRAPHICS_VARIABLES: [&str; 17] = [
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "__EGL_VENDOR_LIBRARY_DIRS",
    "__EGL_EXTERNAL_PLATFORM_CONFIG_FILENAMES",
    "__EGL_EXTERNAL_PLATFORM_CONFIG_DIRS",
    "__GLX_VENDOR_LIBRARY_NAME",
    "__NV_PRIME_RENDER_OFFLOAD",
    "EGL_PLATFORM",
    "GBM_BACKEND",
    "GBM_BACKENDS_PATH",
    "LIBGL_ALWAYS_SOFTWARE",
    "LIBGL_DRIVERS_PATH",
    "MESA_LOADER_DRIVER_OVERRIDE",
    "GALLIUM_DRIVER",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "SteamGameId",
    "PPO_STEAM_LD_PRELOAD",
];

/// What decides which OpenGL driver Dolphin gets on Linux: the variables set for it, the drivers installed for EGL,
/// and NVIDIA's kernel module and EGL library, whose versions must match. Bug reports #1092 and #1094 (RTX 5070 Ti,
/// Hyprland): Dolphin drew on the CPU (Mesa's llvmpipe) at 45 fps, and nothing in the report said why NVIDIA's EGL was
/// passed over. `list`: a folder's names (none when it isn't there), `read`: a file's text.
pub fn describe_graphics_setup(
    env: &dyn Fn(&str) -> Option<String>,
    list: &dyn Fn(&str) -> Vec<String>,
    read: &dyn Fn(&str) -> Option<String>,
) -> String {
    let or_none = |mut names: Vec<String>| {
        names.sort();
        if names.is_empty() { "none".to_string() } else { names.join(" ") }
    };
    let set = GRAPHICS_VARIABLES.iter().filter_map(|name| env(name).filter(|v| !v.is_empty()).map(|v| format!("{name}={v}"))).collect();
    let all = |dirs: &[&str]| dirs.iter().flat_map(|dir| list(dir)).collect::<Vec<_>>();
    let libraries = all(&["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu"]);
    let mut nvidia: Vec<String> = libraries.into_iter().filter(|name| name.starts_with("libEGL_nvidia.so.")).collect();
    nvidia.sort();
    nvidia.dedup();
    let module = read("/proc/driver/nvidia/version").and_then(|text| text.lines().next().map(|line| line.trim().to_string()));
    [
        format!("variables {}", or_none(set)),
        format!("EGL drivers {}", or_none(all(&["/etc/glvnd/egl_vendor.d", "/usr/share/glvnd/egl_vendor.d"]))),
        format!("EGL platforms {}", or_none(all(&["/etc/egl/egl_external_platform.d", "/usr/share/egl/egl_external_platform.d"]))),
        format!("NVIDIA EGL {}", or_none(nvidia)),
        format!("NVIDIA module {}", module.unwrap_or_else(|| "none".to_string())),
    ]
    .join("; ")
}

/// [`describe_graphics_setup`] of this PC.
pub fn linux_graphics_setup() -> String {
    describe_graphics_setup(
        &|name| std::env::var(name).ok(),
        &|dir| std::fs::read_dir(dir).map(|all| all.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default(),
        &|file| std::fs::read_to_string(file).ok(),
    )
}

/// A screen as the app gives it (id, size in DIPs, scale factor, refresh rate).
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayLike {
    pub id: f64,
    pub width: f64,
    pub height: f64,
    pub scale_factor: f64,
    pub display_frequency: Option<f64>,
}

/// The screens: size in DIPs, scale and refresh rate, the window's own first.
pub fn describe_displays(displays: &[DisplayLike], window_display: Option<&DisplayLike>) -> String {
    if displays.is_empty() {
        return "unknown".to_string();
    }
    let ordered: Vec<&DisplayLike> = match window_display {
        Some(own) => std::iter::once(own).chain(displays.iter().filter(|d| d.id != own.id)).collect(),
        None => displays.iter().collect(),
    };
    ordered
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let hz = match d.display_frequency {
                Some(hz) if hz != 0.0 && !hz.is_nan() => format!(" {} Hz", number_to_string(math_round(hz))),
                _ => String::new(),
            };
            let mark = if window_display.is_some() && i == 0 { " (the window's)" } else { "" };
            format!("{}x{} at {}x{hz}{mark}", number_to_string(d.width), number_to_string(d.height), number_to_string(d.scale_factor))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn puts_chromiums_gpu_status_on_one_line_sorted() {
        assert_eq!(
            describe_gpu_status(Some(&json!({ "rasterization": "enabled", "gpu_compositing": "disabled_software" }))),
            "gpu_compositing disabled_software, rasterization enabled"
        );
        assert_eq!(describe_gpu_status(None), "unknown");
    }

    #[test]
    fn names_the_linux_session_and_what_picks_wayland_or_x11() {
        let env = |name: &str| match name {
            "XDG_SESSION_TYPE" => Some("wayland".to_string()),
            "XDG_CURRENT_DESKTOP" => Some("Hyprland".to_string()),
            "WAYLAND_DISPLAY" => Some("wayland-1".to_string()),
            "DISPLAY" => Some(":0".to_string()),
            _ => None,
        };
        let line = describe_display_session(&env, &|name| if name == "ozone-platform-hint" { "auto".to_string() } else { String::new() });
        assert_eq!(
            line,
            "session wayland, desktop Hyprland, WAYLAND_DISPLAY set, DISPLAY set, --ozone-platform -, \
             --ozone-platform-hint auto, ELECTRON_OZONE_PLATFORM_HINT -"
        );
    }

    #[test]
    fn names_what_picks_the_graphics_driver() {
        let env = |name: &str| (name == "__EGL_VENDOR_LIBRARY_DIRS").then(|| "/x".to_string());
        let list = |dir: &str| match dir {
            "/usr/share/glvnd/egl_vendor.d" => vec!["50_mesa.json".to_string(), "10_nvidia.json".to_string()],
            "/usr/lib" | "/usr/lib64" => vec!["libEGL_nvidia.so.0".to_string(), "libEGL_nvidia.so.620.85.02".to_string(), "libc.so.6".to_string()],
            _ => Vec::new(),
        };
        let read = |_: &str| Some("NVRM version: NVIDIA 620.85.02\nGCC version: 15\n".to_string());
        assert_eq!(
            describe_graphics_setup(&env, &list, &read),
            "variables __EGL_VENDOR_LIBRARY_DIRS=/x; EGL drivers 10_nvidia.json 50_mesa.json; EGL platforms none; \
             NVIDIA EGL libEGL_nvidia.so.0 libEGL_nvidia.so.620.85.02; NVIDIA module NVRM version: NVIDIA 620.85.02"
        );
        assert_eq!(
            describe_graphics_setup(&|_| None, &|_| Vec::new(), &|_| None),
            "variables none; EGL drivers none; EGL platforms none; NVIDIA EGL none; NVIDIA module none"
        );
    }

    #[test]
    fn lists_the_screens_with_the_windows_first() {
        let a = DisplayLike { id: 1.0, width: 2560.0, height: 1440.0, scale_factor: 1.0, display_frequency: Some(143.9) };
        let b = DisplayLike { id: 2.0, width: 1920.0, height: 1080.0, scale_factor: 1.5, display_frequency: Some(60.0) };
        assert_eq!(
            describe_displays(&[a.clone(), b.clone()], Some(&b.clone())),
            "1920x1080 at 1.5x 60 Hz (the window's); 2560x1440 at 1x 144 Hz"
        );
        assert_eq!(describe_displays(&[a], None), "2560x1440 at 1x 144 Hz");
        assert_eq!(describe_displays(&[], None), "unknown");
    }
}
