//! The stand-in program for the tests of how the launcher starts programs (`node_spawn`,
//! `node_exec` and every crate that starts one): it is put where the real program would be (a
//! DolphinTool, 7-Zip, tar, the game engine, taskkill...), and records what it sees of how it was
//! started. Never a real program of the launcher's. It uses no crate, so that any crate can build
//! it as a `[[bin]]` of its own (`path = "../common/node_probe/main.rs"`).
//!
//! Beside its own file `<exe>` it reads `<exe>.cfg` (lines `key=value`, all optional; in a value
//! `\n`, `\r`, `\t`, `\\` and `\xHH`, a raw byte, are read as such):
//!
//! - `stdout`, `stderr`: written first, each in one write;
//! - `repeat`, `repeatCount`: then `repeat` written `repeatCount` times to stdout (a write each);
//! - `linger`: then a wait of that many ms (at most two minutes);
//! - `exit`: the exit code (0 when none);
//! - `seenFirst=1`: what it saw is written before anything else (for a test that ends it as soon
//!   as it has printed).
//!
//! and writes `<exe>.seen.json` (after `stdout` and `stderr`, before `repeat`): its raw command
//! line, working folder, environment block in its order (names and values), start-up
//! information, its standard handles (file type, a pipe's name), its console (attached? a window?
//! shown?) and its job (in one? the innermost job's limit flags). Off Windows: its arguments,
//! working folder and environment.

use std::io::Write;

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn unescape(value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'\\' => out.push(b'\\'),
                b'x' if i + 4 <= bytes.len() => {
                    let hex = std::str::from_utf8(&bytes[i + 2..i + 4]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                    if let Some(b) = hex {
                        out.push(b);
                        i += 4;
                        continue;
                    }
                    out.push(b'\\');
                    i += 1;
                    continue;
                }
                _ => {
                    out.push(b'\\');
                    i += 1;
                    continue;
                }
            }
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

struct Config {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    repeat: Vec<u8>,
    repeat_count: u64,
    linger: u64,
    exit: i32,
    seen_first: bool,
}

fn config(exe: &std::path::Path) -> Config {
    let mut c = Config { stdout: Vec::new(), stderr: Vec::new(), repeat: Vec::new(), repeat_count: 0, linger: 0, exit: 0, seen_first: false };
    let mut path = exe.as_os_str().to_owned();
    path.push(".cfg");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key {
            "stdout" => c.stdout = unescape(value),
            "stderr" => c.stderr = unescape(value),
            "repeat" => c.repeat = unescape(value),
            "repeatCount" => c.repeat_count = value.trim().parse().unwrap_or(0),
            "linger" => c.linger = value.trim().parse().unwrap_or(0),
            "exit" => c.exit = value.trim().parse().unwrap_or(0),
            "seenFirst" => c.seen_first = value.trim() == "1",
            _ => {}
        }
    }
    c
}

fn env_json(entries: &[(String, String)]) -> String {
    let items: Vec<String> = entries.iter().map(|(k, v)| format!("[{},{}]", json_string(k), json_string(v))).collect();
    format!("[{}]", items.join(","))
}

#[cfg(windows)]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
mod sys {
    pub type HANDLE = *mut core::ffi::c_void;
    pub type BOOL = i32;

    #[repr(C)]
    pub struct STARTUPINFOW {
        pub cb: u32,
        pub lpReserved: *mut u16,
        pub lpDesktop: *mut u16,
        pub lpTitle: *mut u16,
        pub dwX: u32,
        pub dwY: u32,
        pub dwXSize: u32,
        pub dwYSize: u32,
        pub dwXCountChars: u32,
        pub dwYCountChars: u32,
        pub dwFillAttribute: u32,
        pub dwFlags: u32,
        pub wShowWindow: u16,
        pub cbReserved2: u16,
        pub lpReserved2: *mut u8,
        pub hStdInput: HANDLE,
        pub hStdOutput: HANDLE,
        pub hStdError: HANDLE,
    }

    /// JOBOBJECT_BASIC_LIMIT_INFORMATION's start, enough for its LimitFlags (the rest is room).
    #[repr(C)]
    pub struct ExtendedLimits {
        pub per_process_user_time_limit: i64,
        pub per_job_user_time_limit: i64,
        pub limit_flags: u32,
        pub rest: [u64; 32],
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetCommandLineW() -> *const u16;
        pub fn GetEnvironmentStringsW() -> *mut u16;
        pub fn FreeEnvironmentStringsW(block: *mut u16) -> BOOL;
        pub fn GetStartupInfoW(info: *mut STARTUPINFOW);
        pub fn GetStdHandle(which: u32) -> HANDLE;
        pub fn GetFileType(handle: HANDLE) -> u32;
        pub fn GetFileInformationByHandleEx(handle: HANDLE, class: i32, buffer: *mut core::ffi::c_void, size: u32) -> BOOL;
        pub fn GetConsoleCP() -> u32;
        pub fn GetConsoleWindow() -> HANDLE;
        pub fn GetCurrentProcess() -> HANDLE;
        pub fn IsProcessInJob(process: HANDLE, job: HANDLE, result: *mut BOOL) -> BOOL;
        pub fn QueryInformationJobObject(job: HANDLE, class: i32, info: *mut core::ffi::c_void, size: u32, returned: *mut u32) -> BOOL;
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn IsWindowVisible(window: HANDLE) -> BOOL;
    }
}

#[cfg(windows)]
fn seen() -> String {
    use sys::*;
    // SAFETY: the process's own command line, NUL-terminated.
    let cmdline = unsafe {
        let p = GetCommandLineW();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    };
    let mut env = Vec::new();
    // SAFETY: the environment block: NUL-terminated strings ending with an empty one.
    unsafe {
        let block = GetEnvironmentStringsW();
        let mut p = block;
        loop {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            let entry = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            // (A name may start with "=": the first "=" after its first character ends it.)
            let split = entry.char_indices().skip(1).find(|(_, c)| *c == '=').map_or(entry.len(), |(i, _)| i);
            env.push((entry[..split].to_owned(), entry.get(split + 1..).unwrap_or("").to_owned()));
            p = p.add(n + 1);
        }
        FreeEnvironmentStringsW(block);
    }
    // SAFETY: plain data the call fills.
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    unsafe { GetStartupInfoW(&mut si) };
    let reserved: Vec<u8> = if si.lpReserved2.is_null() || si.cbReserved2 < 4 {
        Vec::new()
    } else {
        // SAFETY: cbReserved2 bytes at lpReserved2, given by the parent.
        unsafe { std::slice::from_raw_parts(si.lpReserved2, si.cbReserved2 as usize).to_vec() }
    };
    let count = if reserved.len() >= 4 { i32::from_le_bytes(reserved[..4].try_into().unwrap()) } else { -1 };
    let flags: Vec<u8> = if count > 0 { reserved.get(4..4 + count as usize).map(<[u8]>::to_vec).unwrap_or_default() } else { Vec::new() };
    let handles: Vec<String> = [-10i32, -11, -12]
        .iter()
        .map(|&n| {
            // SAFETY: the process's own standard handles.
            unsafe {
                let h = GetStdHandle(n as u32);
                let kind = GetFileType(h);
                let mut buf = [0u8; 1024];
                // FileNameInfo = 2
                let name = if GetFileInformationByHandleEx(h, 2, buf.as_mut_ptr() as _, buf.len() as u32) != 0 {
                    let len = (u32::from_le_bytes(buf[..4].try_into().unwrap()) as usize / 2).min(510);
                    let units: Vec<u16> = buf[4..4 + len * 2].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    json_string(&String::from_utf16_lossy(&units))
                } else {
                    "null".to_owned()
                };
                format!("{{\"type\":{kind},\"name\":{name}}}")
            }
        })
        .collect();
    // SAFETY: plain queries of the process itself.
    let (console, window, visible) = unsafe {
        let window = GetConsoleWindow();
        (GetConsoleCP() != 0, !window.is_null(), !window.is_null() && IsWindowVisible(window) != 0)
    };
    let mut in_job: BOOL = 0;
    // SAFETY: as above; a null job asks about any job.
    unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) };
    let limits = if in_job != 0 {
        // SAFETY: JobObjectExtendedLimitInformation (9) of the process's own job, into room enough.
        let mut info: ExtendedLimits = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            QueryInformationJobObject(std::ptr::null_mut(), 9, &mut info as *mut _ as *mut core::ffi::c_void, 144, std::ptr::null_mut())
        };
        if ok != 0 {
            info.limit_flags.to_string()
        } else {
            "null".to_owned()
        }
    } else {
        "null".to_owned()
    };
    let fd_flags: Vec<String> = flags.iter().map(u8::to_string).collect();
    format!(
        "{{\"cmdline\":{},\"cwd\":{},\"env\":{},\"startup\":{{\"flags\":{},\"show\":{},\"reserved\":{},\"fds\":{},\"fdFlags\":[{}]}},\"handles\":[{}],\"console\":{{\"attached\":{},\"window\":{},\"visible\":{}}},\"job\":{{\"in\":{},\"limits\":{}}}}}",
        json_string(&cmdline),
        json_string(&std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()),
        env_json(&env),
        si.dwFlags,
        si.wShowWindow,
        reserved.len(),
        count,
        fd_flags.join(","),
        handles.join(","),
        console,
        window,
        visible,
        in_job != 0,
        limits,
    )
}

#[cfg(not(windows))]
fn seen() -> String {
    let args: Vec<String> = std::env::args().map(|a| json_string(&a)).collect();
    let env: Vec<(String, String)> =
        std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    format!(
        "{{\"argv\":[{}],\"cwd\":{},\"env\":{}}}",
        args.join(","),
        json_string(&std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()),
        env_json(&env),
    )
}

fn main() {
    let exe = std::env::current_exe().unwrap_or_default();
    let c = config(&exe);
    let seen = seen();
    let mut out = exe.as_os_str().to_owned();
    out.push(".seen.json");
    if c.seen_first {
        let _ = std::fs::write(&out, &seen);
    }
    if !c.stdout.is_empty() {
        let _ = std::io::stdout().write_all(&c.stdout);
        let _ = std::io::stdout().flush();
    }
    if !c.stderr.is_empty() {
        let _ = std::io::stderr().write_all(&c.stderr);
        let _ = std::io::stderr().flush();
    }
    if !c.seen_first {
        let _ = std::fs::write(&out, &seen);
    }
    for _ in 0..c.repeat_count {
        if std::io::stdout().write_all(&c.repeat).and_then(|_| std::io::stdout().flush()).is_err() {
            break;
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(c.linger.min(120_000)));
    std::process::exit(c.exit);
}
