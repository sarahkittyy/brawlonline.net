//! Node's `path.join`, `path.normalize` and `path.dirname` (lib/path.js of Node 20, the launcher's Electron), for
//! Windows (`path.win32`) and for macOS and Linux (`path.posix`): the paths this crate builds go into
//! manifest.json, into DolphinTool's command line and into messages, so they are Node's, character for character.
//! And `os.tmpdir()` and `fs.mkdtemp()`.
//!
//! The path functions are ppo-dolphin-base's `node_path.rs` (which is checked against Node there), the part this
//! crate needs.
//!
//! TODO(port): use ppo_common's Node path once it has `join` (PORT_NOTES.md, "Needs from others").

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    if cfg!(windows) {
        win32_join(parts)
    } else {
        posix_join(parts)
    }
}

/// `path.dirname(path)`.
pub fn dirname(path: &str) -> String {
    if cfg!(windows) {
        win32_dirname(path)
    } else {
        posix_dirname(path)
    }
}

/// `path.sep`.
pub fn sep() -> &'static str {
    if cfg!(windows) {
        "\\"
    } else {
        "/"
    }
}

/// `os.tmpdir()`: on Windows `TEMP`, else `TMP`, else `<SystemRoot or windir>\temp`, without a
/// trailing backslash unless it is a drive's root; elsewhere `TMPDIR`, `TMP`, `TEMP`, else `/tmp`,
/// without a trailing slash.
pub fn os_tmpdir() -> String {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if cfg!(windows) {
        let mut path = env("TEMP")
            .or_else(|| env("TMP"))
            .unwrap_or_else(|| format!("{}\\temp", env("SystemRoot").or_else(|| env("windir")).unwrap_or_default()));
        if path.len() > 1 && path.ends_with('\\') && !path.ends_with(":\\") {
            path.pop();
        }
        path
    } else {
        let mut path = env("TMPDIR").or_else(|| env("TMP")).or_else(|| env("TEMP")).unwrap_or_else(|| "/tmp".to_string());
        if path.len() > 1 && path.ends_with('/') {
            path.pop();
        }
        path
    }
}

/// `fs.promises.mkdtemp(prefix)`: a new folder named `prefix` and six random letters or digits (only its owner
/// may enter it, on macOS and Linux). Returns its path.
pub fn mkdtemp(prefix: &str) -> crate::Result<String> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut last = None;
    for _ in 0..100 {
        // Not a secret: a name no other folder has. The clock, the process and a count, stirred.
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let mut x = nanos
            ^ (std::process::id() as u64).rotate_left(32)
            ^ NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut suffix = String::new();
        for _ in 0..6 {
            x ^= x >> 33;
            x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
            x ^= x >> 33;
            suffix.push(CHARS[(x % CHARS.len() as u64) as usize] as char);
            x = x.rotate_left(17).wrapping_add(nanos);
        }
        let dir = format!("{prefix}{suffix}");
        #[allow(unused_mut)]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => last = Some(err),
            Err(err) => return Err(crate::Error::io_path(&err, "mkdtemp", format!("{prefix}XXXXXX"))),
        }
    }
    let err = last.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::AlreadyExists));
    Err(crate::Error::io_path(&err, "mkdtemp", format!("{prefix}XXXXXX")))
}

fn is_sep(c: u8) -> bool {
    c == b'/' || c == b'\\'
}

fn is_posix_sep(c: u8) -> bool {
    c == b'/'
}

fn is_device_root(c: u8) -> bool {
    c.is_ascii_alphabetic()
}

// Every index below is at an ASCII character or the string's end, so slicing the UTF-8 bytes gives
// what Node's UTF-16 slices give.

/// lib/path.js normalizeString: resolves `.` and `..` elements.
fn normalize_string(path: &str, allow_above_root: bool, separator: char, is_separator: fn(u8) -> bool) -> String {
    let bytes = path.as_bytes();
    let mut res = String::new();
    let mut last_segment_length: isize = 0;
    let mut last_slash: isize = -1;
    let mut dots: i32 = 0;
    let mut code: u8 = 0;
    let len = bytes.len() as isize;
    let mut i: isize = 0;
    while i <= len {
        if i < len {
            code = bytes[i as usize];
        } else if is_separator(code) {
            break;
        } else {
            code = b'/';
        }

        if is_separator(code) {
            if last_slash == i - 1 || dots == 1 {
                // NOOP
            } else if dots == 2 {
                let rb = res.as_bytes();
                if rb.len() < 2 || last_segment_length != 2 || rb[rb.len() - 1] != b'.' || rb[rb.len() - 2] != b'.' {
                    if res.len() > 2 {
                        match res.rfind(separator) {
                            None => {
                                res.clear();
                                last_segment_length = 0;
                            }
                            Some(at) => {
                                res.truncate(at);
                                last_segment_length = match res.rfind(separator) {
                                    // (As Node counts it, in UTF-16 units; only its being 2 is ever asked.)
                                    Some(prev) => res[prev + 1..].encode_utf16().count() as isize,
                                    None => res.encode_utf16().count() as isize,
                                };
                            }
                        }
                        last_slash = i;
                        dots = 0;
                        i += 1;
                        continue;
                    } else if !res.is_empty() {
                        res.clear();
                        last_segment_length = 0;
                        last_slash = i;
                        dots = 0;
                        i += 1;
                        continue;
                    }
                }
                if allow_above_root {
                    if !res.is_empty() {
                        res.push(separator);
                    }
                    res.push_str("..");
                    last_segment_length = 2;
                }
            } else {
                let segment = &path[(last_slash + 1) as usize..i as usize];
                if !res.is_empty() {
                    res.push(separator);
                }
                res.push_str(segment);
                last_segment_length = segment.encode_utf16().count() as isize;
            }
            last_slash = i;
            dots = 0;
        } else if code == b'.' && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
        i += 1;
    }
    res
}

/// What `win32.resolve` and `win32.normalize` find at a path's start.
struct Win32Root {
    root_end: usize,
    device: String,
    is_absolute: bool,
    /// The whole path is a UNC root (`\\server\share`), nothing after it.
    unc_only: Option<(String, String)>,
}

fn win32_root(path: &str, for_resolve: bool) -> Win32Root {
    let b = path.as_bytes();
    let len = b.len();
    let mut root = Win32Root { root_end: 0, device: String::new(), is_absolute: false, unc_only: None };
    if len == 0 {
        return root;
    }
    let code = b[0];
    if len == 1 {
        if is_sep(code) {
            root.root_end = 1;
            root.is_absolute = true;
        }
    } else if is_sep(code) {
        // Possible UNC root
        root.is_absolute = true;
        if is_sep(b[1]) {
            let mut j = 2;
            let mut last = j;
            while j < len && !is_sep(b[j]) {
                j += 1;
            }
            if j < len && j != last {
                let first_part = &path[last..j];
                last = j;
                while j < len && is_sep(b[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_sep(b[j]) {
                        j += 1;
                    }
                    if for_resolve {
                        if j == len || j != last {
                            root.device = format!("\\\\{first_part}\\{}", &path[last..j]);
                            root.root_end = j;
                        }
                    } else if j == len {
                        root.unc_only = Some((first_part.to_string(), path[last..].to_string()));
                    } else if j != last {
                        root.device = format!("\\\\{first_part}\\{}", &path[last..j]);
                        root.root_end = j;
                    }
                }
            }
        } else {
            root.root_end = 1;
        }
    } else if is_device_root(code) && b[1] == b':' {
        root.device = path[..2].to_string();
        root.root_end = 2;
        if len > 2 && is_sep(b[2]) {
            root.is_absolute = true;
            root.root_end = 3;
        }
    }
    root
}

fn win32_normalize(path: &str) -> String {
    let b = path.as_bytes();
    let len = b.len();
    if len == 0 {
        return ".".into();
    }
    if len == 1 {
        return if is_posix_sep(b[0]) { "\\".into() } else { path.to_string() };
    }
    let root = win32_root(path, false);
    if let Some((server, share)) = root.unc_only {
        return format!("\\\\{server}\\{share}\\");
    }
    let has_device = !root.device.is_empty();
    let mut tail = if root.root_end < len {
        normalize_string(&path[root.root_end..], !root.is_absolute, '\\', is_sep)
    } else {
        String::new()
    };
    if tail.is_empty() && !root.is_absolute {
        tail.push('.');
    }
    if !tail.is_empty() && is_sep(b[len - 1]) {
        tail.push('\\');
    }
    if !root.is_absolute && !has_device && path.contains(':') {
        // A relative path whose tail Windows could read as a drive or a device (CVE-2024-36139,
        // CVE-2025-23084): kept relative.
        let tb = tail.as_bytes();
        if tb.len() >= 2 && is_device_root(tb[0]) && tb[1] == b':' {
            return format!(".\\{tail}");
        }
        let mut from = 0;
        while let Some(found) = path[from..].find(':') {
            let index = from + found;
            if index == len - 1 || is_sep(b[index + 1]) {
                return format!(".\\{tail}");
            }
            from = index + 1;
        }
    }
    if !has_device {
        return if root.is_absolute { format!("\\{tail}") } else { tail };
    }
    if root.is_absolute {
        format!("{}\\{tail}", root.device)
    } else {
        format!("{}{tail}", root.device)
    }
}

fn win32_join(parts: &[&str]) -> String {
    let mut joined: Option<String> = None;
    let mut first_part = "";
    for part in parts {
        if !part.is_empty() {
            match &mut joined {
                None => {
                    joined = Some(part.to_string());
                    first_part = part;
                }
                Some(j) => {
                    j.push('\\');
                    j.push_str(part);
                }
            }
        }
    }
    let Some(mut joined) = joined else {
        return ".".into();
    };

    // The joined path must not start with two slashes (normalize would take it for a UNC path),
    // unless the first part clearly is one: exactly two slashes, then something else.
    let fb = first_part.as_bytes();
    let mut needs_replace = true;
    let mut slash_count = 0;
    if is_sep(fb[0]) {
        slash_count += 1;
        if fb.len() > 1 && is_sep(fb[1]) {
            slash_count += 1;
            if fb.len() > 2 {
                if is_sep(fb[2]) {
                    slash_count += 1;
                } else {
                    needs_replace = false;
                }
            }
        }
    }
    if needs_replace {
        let jb = joined.as_bytes();
        while slash_count < jb.len() && is_sep(jb[slash_count]) {
            slash_count += 1;
        }
        if slash_count >= 2 {
            joined = format!("\\{}", &joined[slash_count..]);
        }
    }
    win32_normalize(&joined)
}

fn win32_dirname(path: &str) -> String {
    let b = path.as_bytes();
    let len = b.len();
    if len == 0 {
        return ".".into();
    }
    let mut root_end: isize = -1;
    let mut offset: usize = 0;
    let code = b[0];
    if len == 1 {
        return if is_sep(code) { path.to_string() } else { ".".into() };
    }
    if is_sep(code) {
        root_end = 1;
        offset = 1;
        if is_sep(b[1]) {
            let mut j = 2;
            let mut last = j;
            while j < len && !is_sep(b[j]) {
                j += 1;
            }
            if j < len && j != last {
                last = j;
                while j < len && is_sep(b[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_sep(b[j]) {
                        j += 1;
                    }
                    if j == len {
                        // A UNC root only
                        return path.to_string();
                    }
                    if j != last {
                        // The separator after the UNC root counts as a root on top of it.
                        root_end = (j + 1) as isize;
                        offset = j + 1;
                    }
                }
            }
        }
    } else if is_device_root(code) && b[1] == b':' {
        root_end = if len > 2 && is_sep(b[2]) { 3 } else { 2 };
        offset = root_end as usize;
    }

    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut i = len as isize - 1;
    while i >= offset as isize {
        if is_sep(b[i as usize]) {
            if !matched_slash {
                end = i;
                break;
            }
        } else {
            matched_slash = false;
        }
        i -= 1;
    }
    if end == -1 {
        if root_end == -1 {
            return ".".into();
        }
        end = root_end;
    }
    path[..end as usize].to_string()
}

fn posix_normalize(path: &str) -> String {
    let b = path.as_bytes();
    if b.is_empty() {
        return ".".into();
    }
    let is_absolute = b[0] == b'/';
    let trailing_separator = b[b.len() - 1] == b'/';
    let mut normalized = normalize_string(path, !is_absolute, '/', is_posix_sep);
    if normalized.is_empty() {
        if is_absolute {
            return "/".into();
        }
        return if trailing_separator { "./".into() } else { ".".into() };
    }
    if trailing_separator {
        normalized.push('/');
    }
    if is_absolute {
        format!("/{normalized}")
    } else {
        normalized
    }
}

fn posix_join(parts: &[&str]) -> String {
    let joined: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    if joined.is_empty() {
        return ".".into();
    }
    posix_normalize(&joined.join("/"))
}

fn posix_dirname(path: &str) -> String {
    let b = path.as_bytes();
    if b.is_empty() {
        return ".".into();
    }
    let has_root = b[0] == b'/';
    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut i = b.len() as isize - 1;
    while i >= 1 {
        if b[i as usize] == b'/' {
            if !matched_slash {
                end = i;
                break;
            }
        } else {
            matched_slash = false;
        }
        i -= 1;
    }
    if end == -1 {
        return if has_root { "/".into() } else { ".".into() };
    }
    if has_root && end == 1 {
        return "//".into();
    }
    path[..end as usize].to_string()
}

