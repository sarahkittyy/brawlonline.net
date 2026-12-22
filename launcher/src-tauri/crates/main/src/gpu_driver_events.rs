//! The graphics driver's errors and resets from the system's own log,
//! for gpu-driver-events.txt of a logs zip.

use crate::js_regex::{is_space, DOT, NOT_S, S};
use crate::logs_archive::local_fields;
use crate::node_exec::{exec_file, ExecOptions, ExecOutcome};
use futures::future::BoxFuture;
use ppo_common::js;
use regex::Regex;
use std::sync::OnceLock;

/// The System log's display driver sources: NVIDIA (nvlddmkm: 13 "Graphics Exception", 153 "Error occurred on
/// GPUID"), AMD (amdkmdag, amdkmdap), Intel (igfx, igfxn) and Windows' own Display 4101 ("Display driver ...
/// stopped responding and has successfully recovered", a TDR). A game whose GPU is reset dies on a lost device
/// (EmissaryRecomp: vkQueueSubmit VK_ERROR_DEVICE_LOST; Dolphin: D3D "device instance has been suspended"), and
/// these say when the driver itself reset (bug report #364).
const DRIVER_SOURCES: [&str; 6] = ["nvlddmkm", "amdkmdag", "amdkmdap", "igfx", "igfxn", "Display"];

/// How far back the events go, and at most how many.
const EVENT_DAYS: u64 = 14;
const MAX_EVENTS: usize = 200;
const WEVTUTIL_TIMEOUT_MS: u64 = 5000;

/// wevtutil's XPath query for the driver events of the last EVENT_DAYS days.
pub fn driver_events_query() -> String {
    let providers = DRIVER_SOURCES.map(|name| format!("@Name='{name}'")).join(" or ");
    format!("*[System[Provider[{providers}] and TimeCreated[timediff(@SystemTime) <= {}]]]", EVENT_DAYS * 86_400_000)
}

fn unescape_xml(text: &str) -> String {
    let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    // .replace(/&#(\d+);/g, (_, code) => String.fromCharCode(Number(code))): UTF-16 units.
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("&#") {
        units.extend(rest[..at].encode_utf16());
        let after = &rest[at + 2..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after.as_bytes().get(digits) == Some(&b';') {
            units.push(js::to_uint32(js::string_to_number(&after[..digits])) as u16);
            rest = &after[digits + 1..];
        } else {
            units.extend("&#".encode_utf16());
            rest = after;
        }
    }
    units.extend(rest.encode_utf16());
    String::from_utf16_lossy(&units).replace("&amp;", "&")
}

fn regex(cell: &'static OnceLock<Regex>, pattern: impl FnOnce() -> String) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&pattern()).expect("a pattern"))
}

fn tag(xml: &str, regex: &Regex) -> Option<String> {
    regex.captures(xml).map(|m| unescape_xml(&m[1]))
}

/// One line per event of `wevtutil qe System /f:RenderedXml` output, oldest first, times in this PC's local time
/// as the launcher's main.log has them: "2026-11-26 22:21:30 nvlddmkm 153 Error: \Device\Video3 | Error occurred
/// on GPUID: 100". The message if Windows renders one, else the event's data strings.
pub fn driver_event_lines(xml: &str) -> Vec<String> {
    driver_event_lines_in(xml, &local_fields)
}

/// [`driver_event_lines`] with the time zone given: a time's local year, month, day, hours, minutes, seconds.
pub fn driver_event_lines_in(xml: &str, local: &dyn Fn(f64) -> [i64; 6]) -> Vec<String> {
    static EVENT: OnceLock<Regex> = OnceLock::new();
    static PROVIDER: OnceLock<Regex> = OnceLock::new();
    static EVENT_ID: OnceLock<Regex> = OnceLock::new();
    static CREATED: OnceLock<Regex> = OnceLock::new();
    static RENDERED_LEVEL: OnceLock<Regex> = OnceLock::new();
    static LEVEL: OnceLock<Regex> = OnceLock::new();
    static MESSAGE: OnceLock<Regex> = OnceLock::new();
    static DATA: OnceLock<Regex> = OnceLock::new();
    static SPACES: OnceLock<Regex> = OnceLock::new();
    let mut lines = Vec::new();
    for event in regex(&EVENT, || format!(r"(?s)<Event(?:{S}|>).*?</Event>")).find_iter(xml) {
        let event = event.as_str();
        let source = tag(event, regex(&PROVIDER, || r"<Provider Name='([^']*)'".into())).unwrap_or_else(|| "?".into());
        let id = tag(event, regex(&EVENT_ID, || r"<EventID[^>]*>([0-9]+)</EventID>".into())).unwrap_or_else(|| "?".into());
        let created = tag(event, regex(&CREATED, || r"<TimeCreated SystemTime='([^']*)'".into()));
        let when = match &created {
            Some(created) => {
                // new Date(created): the time format of the event log (README.md for other spellings).
                let ms = ppo_dolphin_base::js::date_parse(created);
                if ms.is_nan() {
                    created.clone()
                } else {
                    // format(date, "yyyy-MM-dd HH:mm:ss")
                    let [year, month, day, hours, minutes, seconds] = local(ms);
                    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}:{seconds:02}")
                }
            }
            None => "?".to_string(),
        };
        let level = tag(event, regex(&RENDERED_LEVEL, || r"(?s)<RenderingInfo.*?<Level>([^<]*)</Level>".into())).unwrap_or_else(|| {
            format!("level {}", tag(event, regex(&LEVEL, || r"<Level>([0-9]+)".into())).unwrap_or_else(|| "null".into()))
        });
        let message = tag(event, regex(&MESSAGE, || r"(?s)<Message>(.*?)</Message>".into())).map(|m| js::trim(&m).to_string());
        let data: Vec<String> = regex(&DATA, || r"(?s)<Data(?: [^>]*)?>(.*?)</Data>".into())
            .captures_iter(event)
            .map(|m| js::trim(&unescape_xml(&m[1])).to_string())
            .filter(|d| !d.is_empty())
            .collect();
        let text = message.filter(|m| !m.is_empty()).unwrap_or_else(|| data.join(" | "));
        let mut line = format!("{when} {source} {id} {level}");
        if !text.is_empty() {
            line.push_str(": ");
            line.push_str(&regex(&SPACES, || format!("{S}+")).replace_all(&text, " "));
        }
        lines.push(line);
    }
    // wevtutil reads newest first (/rd:true, so /c keeps the newest); the logs read oldest first.
    lines.reverse();
    lines
}

/// A kernel log line from a graphics driver (amdgpu, i915/xe, nouveau, NVIDIA's NVRM and nvidia-modeset, drm itself)...
fn kernel_gpu_driver() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    regex(&REGEX, || r"(?i-u)\b(amdgpu|radeon|i915|xe|nouveau|NVRM|nvidia-modeset|drm)\b".into())
}

/// ...that tells of a hang, reset or fault: amdgpu's "ring gfx_0.0.0 timeout" is followed by "Process information:
/// process X pid N thread Y" (kernels since 6.10: " Process X pid N thread Y pid M"), the program whose GPU work
/// hung; then "GPU reset begin!" / "VRAM is lost". A "[gfxhub] page fault" is followed by the same Process line,
/// "in page starting at address 0x... from client ..." and the fault status lines (bug report #463, kernel 6.18:
/// only the "page fault" and "Faulty UTCL2 client ID" lines were kept, so not whose shader read the bad address).
fn kernel_gpu_event() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    // The letters match in either case as ASCII only, as JavaScript's `i` without `u` does; the
    // word boundaries are ASCII's; `\S` and `.` are JavaScript's.
    regex(&REGEX, || {
        let a = |text: &str| format!("(?i-u:{text})");
        [
            a(r"timeout|timed out|\breset|\bfault|\bhang|guilty|\blost\b|process information"),
            format!("{}{NOT_S}{DOT}*{}", a(r"\bProcess "), a(" pid [0-9]")),
            a(r"in page starting at address|PROTECTION_FAULT_STATUS|\b(MORE_FAULTS|WALKER_ERROR|PERMISSION_FAULTS|MAPPING_ERROR|RW):|recover|\berror|\bfail|\bXid\b"),
        ]
        .join("|")
    })
}

/// The graphics driver's hang/reset/fault lines of journalctl's (or dmesg's) kernel log output, the newest
/// MAX_EVENTS, oldest first. Bug report #412 (Steam Deck): Mesa closed Dolphin with "amdgpu: The CS has cancelled
/// because the context is lost. This context is innocent." again and again, and only the kernel's lines say which
/// program's GPU work hung the GPU.
pub fn kernel_gpu_event_lines(text: &str) -> Vec<String> {
    // text.split(/\r?\n/).map((line) => line.trimEnd()): a `\r` left at a line's end is trimmed with the rest.
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches(is_space))
        .filter(|line| kernel_gpu_driver().is_match(line) && kernel_gpu_event().is_match(line))
        .collect();
    lines[lines.len().saturating_sub(MAX_EVENTS)..].iter().map(|line| line.to_string()).collect()
}

/// How a program is run: `execFile(file, args, options)`.
pub type Runner = dyn Fn(String, Vec<String>, ExecOptions) -> BoxFuture<'static, ExecOutcome> + Send + Sync;

fn real_runner(file: String, args: Vec<String>, options: ExecOptions) -> BoxFuture<'static, ExecOutcome> {
    Box::pin(async move { exec_file(&file, &args, options).await })
}

/// The text of gpu-driver-events.txt in a Linux logs zip: the kernel log's GPU driver events; never rejects.
pub async fn kernel_gpu_events_text() -> String {
    kernel_gpu_events_text_with(&real_runner).await
}

pub async fn kernel_gpu_events_text_with(run: &Runner) -> String {
    let header = format!(
        "Graphics driver hangs, resets and faults in the kernel log, the last {EVENT_DAYS} days (local time). \
         amdgpu \"ring ... timeout\" + \"Process information\" = the program whose GPU work hung; \
         \"GPU reset\" = the driver reset the GPU (Mesa then closes OpenGL programs: \"context is lost\").\n\n"
    );
    let strings = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let since = format!("--since=-{EVENT_DAYS}d");
    let sources: [(&str, Vec<String>); 2] = [
        // Every boot's kernel messages (--dmesg would be this boot's only); readable by the wheel group (SteamOS' deck).
        ("journalctl", strings(&["_TRANSPORT=kernel", &since, "--no-pager", "-q", "-o", "short-iso", "--no-hostname"])),
        // This boot's only, where there is no journal or it can't be read.
        ("dmesg", strings(&["--time-format", "iso"])),
    ];
    let mut failures: Vec<String> = Vec::new();
    for (file, args) in sources {
        let options = ExecOptions { timeout_ms: WEVTUTIL_TIMEOUT_MS, max_buffer: 64 * 1024 * 1024, windows_hide: false };
        let outcome = run(file.to_string(), args, options).await;
        // err && !stdout ? reject(err) : resolve(stdout)
        if let (Some(error), true) = (&outcome.error, outcome.stdout.is_empty()) {
            failures.push(format!("{file} failed: {error}"));
            continue;
        }
        if js::trim(&outcome.stdout).is_empty() {
            failures.push(format!("{file}: nothing (no permission to read the kernel log?)"));
            continue;
        }
        let lines = kernel_gpu_event_lines(&outcome.stdout);
        return format!("{header}{file}:\n{}\n", if lines.is_empty() { "none".to_string() } else { lines.join("\n") });
    }
    format!("{header}{}\n", failures.join("\n"))
}

/// An X server log's errors and warnings and everything NVIDIA's X driver says ("NVIDIA(0): Setting mode",
/// "NVIDIA(GPU-0): WAIT ..."), the newest MAX_EVENTS, oldest first. That driver logs here, not in the kernel log (bug
/// report #960: on NVIDIA with X11 the whole desktop stopped for 2 s at a time while EmissaryRecomp was fullscreen,
/// each time in the game's present, and gpu-driver-events.txt said "none").
pub fn xorg_log_lines(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches(is_space))
        .filter(|line| ["(EE)", "(WW)", "NVIDIA("].iter().any(|mark| line.contains(mark)))
        .collect();
    lines[lines.len().saturating_sub(MAX_EVENTS)..].iter().map(|line| line.to_string()).collect()
}

/// Where the X server of `display` ($DISPLAY, ":1" or ":1.0") logs: in the home folder when it runs as the player,
/// else in /var/log.
pub fn xorg_log_paths(home: &str, display: &str) -> [String; 2] {
    let number: String = display.rsplit(':').next().unwrap_or("").chars().take_while(char::is_ascii_digit).collect();
    let number = if number.is_empty() { "0" } else { &number };
    [format!("{home}/.local/share/xorg/Xorg.{number}.log"), format!("/var/log/Xorg.{number}.log")]
}

/// The text of xorg-log.txt in a Linux logs zip: the newer of the two logs' lines. `None` without a log (Wayland).
/// The log counts seconds since the PC started, so `uptime` (/proc/uptime) says how many that is now.
pub fn xorg_log_text(paths: &[String], uptime: Option<&str>) -> Option<String> {
    let path = paths
        .iter()
        .filter_map(|path| Some((std::fs::metadata(path).ok()?.modified().ok()?, path)))
        .max()
        .map(|(_, path)| path)?;
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    let lines = xorg_log_lines(&text);
    let now = uptime.and_then(|uptime| uptime.split_whitespace().next()).unwrap_or("unknown");
    Some(format!(
        "The X server's errors, warnings and NVIDIA lines, from {path}. [ ] = seconds since the PC started, now {now}.\n\n{}\n",
        if lines.is_empty() { "none".to_string() } else { lines.join("\n") }
    ))
}

/// The text of gpu-driver-events.txt in a logs zip; never rejects.
pub async fn driver_events_text() -> String {
    driver_events_text_with(&real_runner).await
}

pub async fn driver_events_text_with(run: &Runner) -> String {
    let header = format!(
        "Display driver events in the Windows System log, the last {EVENT_DAYS} days (local time). \
         Display 4101 = the driver stopped responding and Windows reset it (TDR); \
         nvlddmkm 13/153, amdkmdag, igfx = the driver's own errors.\n\n"
    );
    let args = vec![
        "qe".to_string(),
        "System".to_string(),
        format!("/q:{}", driver_events_query()),
        "/f:RenderedXml".to_string(),
        format!("/c:{MAX_EVENTS}"),
        "/rd:true".to_string(),
    ];
    let options = ExecOptions { timeout_ms: WEVTUTIL_TIMEOUT_MS, max_buffer: 16 * 1024 * 1024, windows_hide: true };
    let outcome = run("wevtutil".to_string(), args, options).await;
    if let Some(error) = outcome.error {
        return format!("{header}wevtutil failed: {error}\n");
    }
    let lines = driver_event_lines(&outcome.stdout);
    format!("{header}{}\n", if lines.is_empty() { "none".to_string() } else { lines.join("\n") })
}
