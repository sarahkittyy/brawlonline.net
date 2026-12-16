//! What a program started by the launcher sees of how it was started, for the spawn golden
//! (tests/golden/spawn.json has what it saw when Node's spawn started it, tests/cases/node_spawn.rs
//! starts it with `node_spawn::spawn`). Never a real program of the launcher's.
//!
//! It writes JSON to the file named by `PPO_PROBE_OUT`: its raw command line (`GetCommandLineW`),
//! its working folder, its environment block's names in their order (the values of those starting
//! with `PPO_PROBE` too), its start-up information (flags, window show state, the C runtime's
//! descriptor table: count and flags) and what its three standard handles are (file type, a pipe's
//! name), after writing `PPO_PROBE_STDOUT` to stdout and `PPO_PROBE_STDERR` to stderr. Then it waits
//! `PPO_PROBE_LINGER` ms (at most a minute) and exits with `PPO_PROBE_EXIT`.

#[cfg(windows)]
fn probe() -> serde_json::Value {
    use serde_json::json;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandleEx, GetFileType, FileNameInfo};
    use windows_sys::Win32::System::Console::GetStdHandle;
    use windows_sys::Win32::System::Environment::{FreeEnvironmentStringsW, GetCommandLineW, GetEnvironmentStringsW};
    use windows_sys::Win32::System::Threading::{GetStartupInfoW, STARTUPINFOW};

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
            let (name, value) = (&entry[..split], entry.get(split + 1..).unwrap_or(""));
            if name.to_uppercase().starts_with("PPO_PROBE") {
                env.push(json!([name, value]));
            } else {
                env.push(json!([name]));
            }
            p = p.add(n + 1);
        }
        FreeEnvironmentStringsW(block);
    }
    // SAFETY: plain data the call fills.
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    unsafe { GetStartupInfoW(&mut si) };
    let reserved: Vec<u8> = if si.lpReserved2.is_null() || si.cbReserved2 < 4 {
        Vec::new()
    } else {
        // SAFETY: cbReserved2 bytes at lpReserved2, given by the parent.
        unsafe { std::slice::from_raw_parts(si.lpReserved2, si.cbReserved2 as usize).to_vec() }
    };
    let count = if reserved.len() >= 4 { i32::from_le_bytes(reserved[..4].try_into().unwrap()) } else { -1 };
    let flags: Vec<u8> = if count > 0 { reserved.get(4..4 + count as usize).map(<[u8]>::to_vec).unwrap_or_default() } else { Vec::new() };
    let handles: Vec<serde_json::Value> = [-10i32, -11, -12]
        .iter()
        .map(|&n| {
            // SAFETY: the process's own standard handles.
            unsafe {
                let h = GetStdHandle(n as u32);
                let kind = GetFileType(h);
                let mut buf = [0u8; 1024];
                let name = if GetFileInformationByHandleEx(h, FileNameInfo, buf.as_mut_ptr() as _, buf.len() as u32) != 0 {
                    let len = u32::from_le_bytes(buf[..4].try_into().unwrap()) as usize / 2;
                    let units: Vec<u16> = buf[4..4 + len * 2].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    Some(String::from_utf16_lossy(&units))
                } else {
                    None
                };
                json!({ "type": kind, "name": name })
            }
        })
        .collect();
    json!({
        "cmdline": cmdline,
        "cwd": std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
        "env": env,
        "startup": {
            "flags": si.dwFlags,
            "show": si.wShowWindow,
            "reserved": reserved.len(),
            "fds": count,
            "fdFlags": flags,
        },
        "handles": handles,
    })
}

#[cfg(not(windows))]
fn probe() -> serde_json::Value {
    serde_json::json!({
        "argv": std::env::args().collect::<Vec<_>>(),
        "cwd": std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
    })
}

fn main() {
    use std::io::Write;
    let seen = probe().to_string();
    if let Ok(text) = std::env::var("PPO_PROBE_STDOUT") {
        let _ = std::io::stdout().write_all(text.as_bytes());
        let _ = std::io::stdout().flush();
    }
    if let Ok(text) = std::env::var("PPO_PROBE_STDERR") {
        let _ = std::io::stderr().write_all(text.as_bytes());
        let _ = std::io::stderr().flush();
    }
    // (After the output: a test that ends it once the file is there has its output then.)
    if let Ok(out) = std::env::var("PPO_PROBE_OUT") {
        let _ = std::fs::write(out, seen);
    }
    let linger: u64 = std::env::var("PPO_PROBE_LINGER").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    std::thread::sleep(std::time::Duration::from_millis(linger.min(60_000)));
    let code: i32 = std::env::var("PPO_PROBE_EXIT").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    std::process::exit(code);
}
