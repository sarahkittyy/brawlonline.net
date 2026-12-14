//! Node's `path` module (lib/path.js of Node 20, the launcher's Electron), as far as src/dolphin
//! uses it: `join`, `resolve`, `normalize`, `dirname`, `basename`, `relative`, for Windows
//! (`path.win32`) and for macOS and Linux (`path.posix`). The paths the launcher builds go into
//! Dolphin's command line, into files and into messages, so they are Node's, character for
//! character: not `std::path`'s (which keeps `/` and `..` as given).
//!
//! The free functions are the running platform's (`path.join` ...); [`Flavor`] gives either.
//!
//! TODO(port): use ppo_common's Node path once it has one (PORT_NOTES.md, "Needs from others").

/// `path.win32` or `path.posix`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Win32,
    Posix,
}

impl Flavor {
    /// `path` itself: win32 on Windows, posix elsewhere.
    pub const fn current() -> Self {
        if cfg!(windows) {
            Flavor::Win32
        } else {
            Flavor::Posix
        }
    }

    /// `path.sep`.
    pub fn sep(self) -> &'static str {
        match self {
            Flavor::Win32 => "\\",
            Flavor::Posix => "/",
        }
    }

    /// `path.delimiter`.
    pub fn delimiter(self) -> &'static str {
        match self {
            Flavor::Win32 => ";",
            Flavor::Posix => ":",
        }
    }

    pub fn join(self, parts: &[&str]) -> String {
        match self {
            Flavor::Win32 => win32_join(parts),
            Flavor::Posix => posix_join(parts),
        }
    }

    pub fn normalize(self, path: &str) -> String {
        match self {
            Flavor::Win32 => win32_normalize(path),
            Flavor::Posix => posix_normalize(path),
        }
    }

    /// `path.resolve(...parts)` with the process's working folder given: `cwd` is `process.cwd()`,
    /// `drive_cwd` Windows' working folder of a drive (`process.env["=C:"]`).
    pub fn resolve_from(self, parts: &[&str], cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
        match self {
            Flavor::Win32 => win32_resolve(parts, cwd, drive_cwd),
            Flavor::Posix => posix_resolve(parts, cwd),
        }
    }

    pub fn dirname(self, path: &str) -> String {
        match self {
            Flavor::Win32 => win32_dirname(path),
            Flavor::Posix => posix_dirname(path),
        }
    }

    pub fn basename(self, path: &str) -> String {
        match self {
            Flavor::Win32 => win32_basename(path),
            Flavor::Posix => posix_basename(path),
        }
    }

    pub fn relative_from(self, from: &str, to: &str, cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
        match self {
            Flavor::Win32 => win32_relative(from, to, cwd, drive_cwd),
            Flavor::Posix => posix_relative(from, to, cwd),
        }
    }

    pub fn is_absolute(self, path: &str) -> bool {
        let b = path.as_bytes();
        match self {
            Flavor::Posix => b.first() == Some(&b'/'),
            Flavor::Win32 => match b.first() {
                None => false,
                Some(&c) if is_sep(c) => true,
                Some(&c) => is_device_root(c) && b.len() > 2 && b[1] == b':' && is_sep(b[2]),
            },
        }
    }
}

fn process_cwd() -> String {
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn process_drive_cwd(device: &str) -> Option<String> {
    std::env::var(format!("={device}")).ok().filter(|v| !v.is_empty())
}

/// `path.sep`.
pub fn sep() -> &'static str {
    Flavor::current().sep()
}

/// `path.delimiter`.
pub fn delimiter() -> &'static str {
    Flavor::current().delimiter()
}

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    Flavor::current().join(parts)
}

/// `path.normalize(path)`.
pub fn normalize(path: &str) -> String {
    Flavor::current().normalize(path)
}

/// `path.resolve(...parts)`.
pub fn resolve(parts: &[&str]) -> String {
    Flavor::current().resolve_from(parts, &process_cwd(), &process_drive_cwd)
}

/// `path.dirname(path)`.
pub fn dirname(path: &str) -> String {
    Flavor::current().dirname(path)
}

/// `path.basename(path)`.
pub fn basename(path: &str) -> String {
    Flavor::current().basename(path)
}

/// `path.relative(from, to)`.
pub fn relative(from: &str, to: &str) -> String {
    Flavor::current().relative_from(from, to, &process_cwd(), &process_drive_cwd)
}

/// `path.isAbsolute(path)`.
pub fn is_absolute(path: &str) -> bool {
    Flavor::current().is_absolute(path)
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

fn win32_resolve(parts: &[&str], cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
    let mut resolved_device = String::new();
    let mut resolved_tail = String::new();
    let mut resolved_absolute = false;

    let mut i = parts.len() as isize - 1;
    while i >= -1 {
        let path: String;
        if i >= 0 {
            path = parts[i as usize].to_string();
            if path.is_empty() {
                i -= 1;
                continue;
            }
        } else if resolved_device.is_empty() {
            path = cwd.to_string();
        } else {
            // Windows has drive-specific working folders: that drive's, else the process's, else
            // (when that is on another drive) the drive's root.
            let mut p = drive_cwd(&resolved_device).unwrap_or_else(|| cwd.to_string());
            let units: Vec<u16> = p.encode_utf16().take(3).collect();
            let head = String::from_utf16_lossy(&units[..units.len().min(2)]);
            let same_drive = head.to_lowercase() == resolved_device.to_lowercase();
            if !same_drive && units.get(2) == Some(&(b'\\' as u16)) {
                p = format!("{resolved_device}\\");
            }
            path = p;
        }
        i -= 1;

        let root = win32_root(&path, true);
        if !root.device.is_empty() {
            if !resolved_device.is_empty() {
                if root.device.to_lowercase() != resolved_device.to_lowercase() {
                    // This path points to another device so it is not applicable
                    continue;
                }
            } else {
                resolved_device = root.device.clone();
            }
        }

        if resolved_absolute {
            if !resolved_device.is_empty() {
                break;
            }
        } else {
            resolved_tail = format!("{}\\{resolved_tail}", &path[root.root_end..]);
            resolved_absolute = root.is_absolute;
            if root.is_absolute && !resolved_device.is_empty() {
                break;
            }
        }
    }

    let tail = normalize_string(&resolved_tail, !resolved_absolute, '\\', is_sep);
    if resolved_absolute {
        format!("{resolved_device}\\{tail}")
    } else {
        let joined = format!("{resolved_device}{tail}");
        if joined.is_empty() {
            ".".into()
        } else {
            joined
        }
    }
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

fn basename_from(path: &str, mut start: usize, is_separator: fn(u8) -> bool) -> String {
    let b = path.as_bytes();
    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut i = b.len() as isize - 1;
    while i >= start as isize {
        if is_separator(b[i as usize]) {
            if !matched_slash {
                start = (i + 1) as usize;
                break;
            }
        } else if end == -1 {
            matched_slash = false;
            end = i + 1;
        }
        i -= 1;
    }
    if end == -1 {
        return String::new();
    }
    path[start..end as usize].to_string()
}

fn win32_basename(path: &str) -> String {
    let b = path.as_bytes();
    // A drive letter's colon is not a separator at the path's end.
    let start = if b.len() >= 2 && is_device_root(b[0]) && b[1] == b':' { 2 } else { 0 };
    basename_from(path, start, is_sep)
}

fn win32_relative(from: &str, to: &str, cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
    if from == to {
        return String::new();
    }
    let from_orig = win32_resolve(&[from], cwd, drive_cwd);
    let to_orig = win32_resolve(&[to], cwd, drive_cwd);
    if from_orig == to_orig {
        return String::new();
    }
    // In UTF-16 units, as Node indexes them: the lower-case copies are compared, the original
    // `to` is sliced.
    let from: Vec<u16> = from_orig.to_lowercase().encode_utf16().collect();
    let to: Vec<u16> = to_orig.to_lowercase().encode_utf16().collect();
    if from == to {
        return String::new();
    }
    let to_orig_units: Vec<u16> = to_orig.encode_utf16().collect();
    let slice = |start: usize, end: usize| -> String {
        let end = end.min(to_orig_units.len());
        let start = start.min(end);
        String::from_utf16_lossy(&to_orig_units[start..end])
    };
    const BACKSLASH: u16 = b'\\' as u16;

    let mut from_start = 0;
    while from_start < from.len() && from[from_start] == BACKSLASH {
        from_start += 1;
    }
    let mut from_end = from.len();
    while from_end > from_start + 1 && from[from_end - 1] == BACKSLASH {
        from_end -= 1;
    }
    let from_len = from_end - from_start;

    let mut to_start = 0;
    while to_start < to.len() && to[to_start] == BACKSLASH {
        to_start += 1;
    }
    let mut to_end = to.len();
    while to_end > to_start + 1 && to[to_end - 1] == BACKSLASH {
        to_end -= 1;
    }
    let to_len = to_end - to_start;

    let length = from_len.min(to_len);
    let mut last_common_sep: isize = -1;
    let mut i = 0;
    while i < length {
        let from_code = from[from_start + i];
        if from_code != to[to_start + i] {
            break;
        } else if from_code == BACKSLASH {
            last_common_sep = i as isize;
        }
        i += 1;
    }

    if i != length {
        if last_common_sep == -1 {
            return to_orig;
        }
    } else {
        if to_len > length {
            if to.get(to_start + i) == Some(&BACKSLASH) {
                // `from` is the exact base path for `to`.
                return slice(to_start + i + 1, usize::MAX);
            }
            if i == 2 {
                // `from` is the device root.
                return slice(to_start + i, usize::MAX);
            }
        }
        if from_len > length {
            if from.get(from_start + i) == Some(&BACKSLASH) {
                // `to` is the exact base path for `from`.
                last_common_sep = i as isize;
            } else if i == 2 {
                // `to` is the device root.
                last_common_sep = 3;
            }
        }
        if last_common_sep == -1 {
            last_common_sep = 0;
        }
    }

    let mut out = String::new();
    let mut k = from_start + last_common_sep as usize + 1;
    while k <= from_end {
        if k == from_end || from[k] == BACKSLASH {
            out.push_str(if out.is_empty() { ".." } else { "\\.." });
        }
        k += 1;
    }

    to_start += last_common_sep as usize;
    if !out.is_empty() {
        return format!("{out}{}", slice(to_start, to_end));
    }
    if to_orig_units.get(to_start) == Some(&BACKSLASH) {
        to_start += 1;
    }
    slice(to_start, to_end)
}

fn posix_resolve(parts: &[&str], cwd: &str) -> String {
    let mut resolved_path = String::new();
    let mut resolved_absolute = false;
    let mut i = parts.len() as isize - 1;
    while i >= -1 && !resolved_absolute {
        let path = if i >= 0 { parts[i as usize] } else { cwd };
        i -= 1;
        if path.is_empty() {
            continue;
        }
        resolved_path = format!("{path}/{resolved_path}");
        resolved_absolute = path.as_bytes()[0] == b'/';
    }
    let resolved = normalize_string(&resolved_path, !resolved_absolute, '/', is_posix_sep);
    if resolved_absolute {
        format!("/{resolved}")
    } else if resolved.is_empty() {
        ".".into()
    } else {
        resolved
    }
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

fn posix_basename(path: &str) -> String {
    basename_from(path, 0, is_posix_sep)
}

fn posix_relative(from: &str, to: &str, cwd: &str) -> String {
    if from == to {
        return String::new();
    }
    let from = posix_resolve(&[from], cwd);
    let to = posix_resolve(&[to], cwd);
    if from == to {
        return String::new();
    }
    let fb = from.as_bytes();
    let tb = to.as_bytes();
    let from_start = 1;
    let from_end = fb.len();
    let from_len = from_end - from_start;
    let to_start = 1;
    let to_len = tb.len() - to_start;

    let length = from_len.min(to_len);
    let mut last_common_sep: isize = -1;
    let mut i = 0;
    while i < length {
        let from_code = fb[from_start + i];
        if from_code != tb[to_start + i] {
            break;
        } else if from_code == b'/' {
            last_common_sep = i as isize;
        }
        i += 1;
    }
    if i == length {
        if to_len > length {
            if tb[to_start + i] == b'/' {
                // `from` is the exact base path for `to`.
                return to[to_start + i + 1..].to_string();
            }
            if i == 0 {
                // `from` is the root.
                return to[to_start + i..].to_string();
            }
        } else if from_len > length {
            if fb[from_start + i] == b'/' {
                // `to` is the exact base path for `from`.
                last_common_sep = i as isize;
            } else if i == 0 {
                // `to` is the root.
                last_common_sep = 0;
            }
        }
    }

    let mut out = String::new();
    let mut k = (from_start as isize + last_common_sep + 1) as usize;
    while k <= from_end {
        if k == from_end || fb[k] == b'/' {
            out.push_str(if out.is_empty() { ".." } else { "/.." });
        }
        k += 1;
    }
    format!("{out}{}", &to[(to_start as isize + last_common_sep) as usize..])
}
