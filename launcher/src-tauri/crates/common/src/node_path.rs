//! Node's `path` (`join`, `normalize`, `resolve`, `relative`, `isAbsolute`, `extname`, `basename`,
//! `dirname`, `sep`, `delimiter`), for Windows paths ([`win32`], [`Flavor::Win32`]) and POSIX ones
//! ([`posix`], [`Flavor::Posix`]); the free functions are the running system's (`path.join`). As
//! in the launcher's Node (20.19.1, Electron 34; tests/golden/node_path.json): the same answers
//! character for character, which `std::path` does not give (Node compares Windows paths without
//! case, keeps `..` handling textual, knows UNC roots and drive-relative paths). Not a file of the
//! TypeScript: what `utils/is_subdirectory.ts` and other callers of `path.relative` stand on.
//!
//! Strings are handled as UTF-16, as in JavaScript: Node lower-cases Windows paths and then indexes
//! the original with offsets found in the lower-cased text.

const BACKSLASH: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;
const DOT: u16 = b'.' as u16;
const COLON: u16 = b':' as u16;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn lower(units: &[u16]) -> Vec<u16> {
    self::units(&text(units).to_lowercase())
}

fn is_path_separator(code: u16) -> bool {
    code == SLASH || code == BACKSLASH
}

fn is_posix_path_separator(code: u16) -> bool {
    code == SLASH
}

fn is_windows_device_root(code: u16) -> bool {
    (code >= b'A' as u16 && code <= b'Z' as u16) || (code >= b'a' as u16 && code <= b'z' as u16)
}

fn last_index_of(haystack: &[u16], needle: u16) -> Option<usize> {
    haystack.iter().rposition(|c| *c == needle)
}

/// `charCodeAt(i)`: NaN past the end, which equals nothing.
fn at(units: &[u16], i: usize) -> Option<u16> {
    units.get(i).copied()
}

// Resolves . and .. elements in a path with directory names
fn normalize_string(path: &[u16], allow_above_root: bool, separator: u16, is_separator: fn(u16) -> bool) -> Vec<u16> {
    let mut res: Vec<u16> = Vec::new();
    let mut last_segment_length: i64 = 0;
    let mut last_slash: i64 = -1;
    let mut dots: i64 = 0;
    let mut code: u16 = 0;
    let len = path.len() as i64;
    let mut i: i64 = 0;
    while i <= len {
        if i < len {
            code = path[i as usize];
        } else if is_separator(code) {
            break;
        } else {
            code = SLASH;
        }

        if is_separator(code) {
            if last_slash == i - 1 || dots == 1 {
                // NOOP
            } else if dots == 2 {
                if res.len() < 2 || last_segment_length != 2 || res[res.len() - 1] != DOT || res[res.len() - 2] != DOT {
                    if res.len() > 2 {
                        match last_index_of(&res, separator) {
                            None => {
                                res.clear();
                                last_segment_length = 0;
                            }
                            Some(last_slash_index) => {
                                res.truncate(last_slash_index);
                                last_segment_length = match last_index_of(&res, separator) {
                                    Some(index) => res.len() as i64 - 1 - index as i64,
                                    None => res.len() as i64,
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
                    res.extend_from_slice(&[DOT, DOT]);
                    last_segment_length = 2;
                }
            } else {
                if !res.is_empty() {
                    res.push(separator);
                }
                res.extend_from_slice(&path[(last_slash + 1) as usize..i as usize]);
                last_segment_length = i - last_slash - 1;
            }
            last_slash = i;
            dots = 0;
        } else if code == DOT && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
        i += 1;
    }
    res
}

/// `path.win32`.
pub mod win32 {
    use super::*;

    /// `path.win32.resolve(...paths)`. `cwd` is `process.cwd()`; `drive_cwd("=C:")` is the current
    /// folder Windows remembers for a drive (`process.env["=C:"]`), if any.
    pub fn resolve(paths: &[&str], cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
        let mut resolved_device: Vec<u16> = Vec::new();
        let mut resolved_tail: Vec<u16> = Vec::new();
        let mut resolved_absolute = false;

        let mut i = paths.len() as i64 - 1;
        while i >= -1 {
            let path: Vec<u16>;
            if i >= 0 {
                path = units(paths[i as usize]);
                // Skip empty entries
                if path.is_empty() {
                    i -= 1;
                    continue;
                }
            } else if resolved_device.is_empty() {
                path = units(cwd);
            } else {
                // Windows has the concept of drive-specific current working
                // directories. If we've resolved a drive letter but not yet an
                // absolute path, get cwd for that drive, or the process cwd if
                // the drive cwd is not available. We're sure the device is not
                // a UNC path at this points, because UNC paths are always absolute.
                let remembered = drive_cwd(&format!("={}", text(&resolved_device))).filter(|p| !p.is_empty());
                let mut candidate = units(&remembered.unwrap_or_else(|| cwd.to_owned()));
                // Verify that a cwd was found and that it actually points
                // to our drive. If not, default to the drive's root.
                let head = &candidate[..candidate.len().min(2)];
                if lower(head) != lower(&resolved_device) && at(&candidate, 2) == Some(BACKSLASH) {
                    candidate = resolved_device.clone();
                    candidate.push(BACKSLASH);
                }
                path = candidate;
            }

            let len = path.len();
            let mut root_end = 0;
            let mut device: Vec<u16> = Vec::new();
            let mut is_absolute = false;
            let code = at(&path, 0).unwrap_or(0);

            // Try to match a root
            if len == 1 {
                if is_path_separator(code) {
                    // `path` contains just a path separator
                    root_end = 1;
                    is_absolute = true;
                }
            } else if is_path_separator(code) {
                // Possible UNC root

                // If we started with a separator, we know we at least have an
                // absolute path of some kind (UNC or otherwise)
                is_absolute = true;

                if at(&path, 1).is_some_and(is_path_separator) {
                    // Matched double path separator at beginning
                    let mut j = 2;
                    let mut last = j;
                    // Match 1 or more non-path separators
                    while j < len && !is_path_separator(path[j]) {
                        j += 1;
                    }
                    if j < len && j != last {
                        let first_part = path[last..j].to_vec();
                        // Matched!
                        last = j;
                        // Match 1 or more path separators
                        while j < len && is_path_separator(path[j]) {
                            j += 1;
                        }
                        if j < len && j != last {
                            // Matched!
                            last = j;
                            // Match 1 or more non-path separators
                            while j < len && !is_path_separator(path[j]) {
                                j += 1;
                            }
                            if j == len || j != last {
                                // We matched a UNC root
                                device = vec![BACKSLASH, BACKSLASH];
                                device.extend_from_slice(&first_part);
                                device.push(BACKSLASH);
                                device.extend_from_slice(&path[last..j]);
                                root_end = j;
                            }
                        }
                    }
                } else {
                    root_end = 1;
                }
            } else if is_windows_device_root(code) && at(&path, 1) == Some(COLON) {
                // Possible device root
                device = path[..2].to_vec();
                root_end = 2;
                if len > 2 && is_path_separator(path[2]) {
                    // Treat separator following drive name as an absolute path
                    // indicator
                    is_absolute = true;
                    root_end = 3;
                }
            }

            if !device.is_empty() {
                if !resolved_device.is_empty() {
                    if lower(&device) != lower(&resolved_device) {
                        // This path points to another device so it is not applicable
                        i -= 1;
                        continue;
                    }
                } else {
                    resolved_device = device;
                }
            }

            if resolved_absolute {
                if !resolved_device.is_empty() {
                    break;
                }
            } else {
                let mut tail = path[root_end..].to_vec();
                tail.push(BACKSLASH);
                tail.extend_from_slice(&resolved_tail);
                resolved_tail = tail;
                resolved_absolute = is_absolute;
                if is_absolute && !resolved_device.is_empty() {
                    break;
                }
            }
            i -= 1;
        }

        // At this point the path should be resolved to a full absolute path,
        // but handle relative paths to be safe (might happen when process.cwd()
        // fails)

        // Normalize the tail path
        let resolved_tail = normalize_string(&resolved_tail, !resolved_absolute, BACKSLASH, is_path_separator);

        let mut out = resolved_device;
        if resolved_absolute {
            out.push(BACKSLASH);
        }
        out.extend_from_slice(&resolved_tail);
        if out.is_empty() {
            return ".".into();
        }
        text(&out)
    }

    /// `path.win32.relative(from, to)`.
    pub fn relative(from: &str, to: &str, cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
        if from == to {
            return String::new();
        }

        let from_orig = units(&resolve(&[from], cwd, drive_cwd));
        let to_orig = units(&resolve(&[to], cwd, drive_cwd));

        if from_orig == to_orig {
            return String::new();
        }

        let from = lower(&from_orig);
        let to = lower(&to_orig);

        if from == to {
            return String::new();
        }

        if from_orig.len() != from.len() || to_orig.len() != to.len() {
            // Lower-casing changed a length (U+0130): compare folder by folder instead of by offset.
            let mut from_split: Vec<&[u16]> = from_orig.split(|c| *c == BACKSLASH).collect();
            let mut to_split: Vec<&[u16]> = to_orig.split(|c| *c == BACKSLASH).collect();
            if from_split.last().is_some_and(|part| part.is_empty()) {
                from_split.pop();
            }
            if to_split.last().is_some_and(|part| part.is_empty()) {
                to_split.pop();
            }

            let from_len = from_split.len();
            let to_len = to_split.len();
            let length = from_len.min(to_len);

            let mut i = 0;
            while i < length {
                if lower(from_split[i]) != lower(to_split[i]) {
                    break;
                }
                i += 1;
            }

            let join = |parts: &[&[u16]]| text(&parts.join(&BACKSLASH));
            if i == 0 {
                return text(&to_orig);
            } else if i == length {
                if to_len > length {
                    return join(&to_split[i..]);
                }
                if from_len > length {
                    return format!("{}..", "..\\".repeat(from_len - 1 - i));
                }
                return String::new();
            }

            return format!("{}{}", "..\\".repeat(from_len - i), join(&to_split[i..]));
        }

        // Trim any leading backslashes
        let mut from_start = 0;
        while from_start < from.len() && from[from_start] == BACKSLASH {
            from_start += 1;
        }
        // Trim trailing backslashes (applicable to UNC paths only)
        let mut from_end = from.len();
        while from_end > from_start + 1 && from[from_end - 1] == BACKSLASH {
            from_end -= 1;
        }
        let from_len = from_end - from_start;

        // Trim any leading backslashes
        let mut to_start = 0;
        while to_start < to.len() && to[to_start] == BACKSLASH {
            to_start += 1;
        }
        // Trim trailing backslashes (applicable to UNC paths only)
        let mut to_end = to.len();
        while to_end > to_start + 1 && to[to_end - 1] == BACKSLASH {
            to_end -= 1;
        }
        let to_len = to_end - to_start;

        // Compare paths to find the longest common path from root
        let length = from_len.min(to_len);
        let mut last_common_sep: i64 = -1;
        let mut i = 0;
        while i < length {
            let from_code = from[from_start + i];
            if Some(from_code) != at(&to, to_start + i) {
                break;
            } else if from_code == BACKSLASH {
                last_common_sep = i as i64;
            }
            i += 1;
        }

        let slice = |units: &[u16], start: usize, end: usize| -> String {
            let end = end.min(units.len());
            if start >= end {
                String::new()
            } else {
                text(&units[start..end])
            }
        };

        // We found a mismatch before the first common path separator was seen, so
        // return the original `to`.
        if i != length {
            if last_common_sep == -1 {
                return text(&to_orig);
            }
        } else {
            if to_len > length {
                if at(&to, to_start + i) == Some(BACKSLASH) {
                    // We get here if `from` is the exact base path for `to`.
                    // For example: from='C:\\foo\\bar'; to='C:\\foo\\bar\\baz'
                    return slice(&to_orig, to_start + i + 1, usize::MAX);
                }
                if i == 2 {
                    // We get here if `from` is the device root.
                    // For example: from='C:\\'; to='C:\\foo'
                    return slice(&to_orig, to_start + i, usize::MAX);
                }
            }
            if from_len > length {
                if at(&from, from_start + i) == Some(BACKSLASH) {
                    // We get here if `to` is the exact base path for `from`.
                    // For example: from='C:\\foo\\bar'; to='C:\\foo'
                    last_common_sep = i as i64;
                } else if i == 2 {
                    // We get here if `to` is the device root.
                    // For example: from='C:\\foo\\bar'; to='C:\\'
                    last_common_sep = 3;
                }
            }
            if last_common_sep == -1 {
                last_common_sep = 0;
            }
        }

        let mut out = String::new();
        // Generate the relative path based on the path difference between `to` and
        // `from`
        let mut i = from_start + last_common_sep as usize + 1;
        while i <= from_end {
            if i == from_end || from[i] == BACKSLASH {
                out.push_str(if out.is_empty() { ".." } else { "\\.." });
            }
            i += 1;
        }

        to_start += last_common_sep as usize;

        // Lastly, append the rest of the destination (`to`) path that comes after
        // the common path parts
        if !out.is_empty() {
            return format!("{out}{}", slice(&to_orig, to_start, to_end));
        }

        if at(&to_orig, to_start) == Some(BACKSLASH) {
            to_start += 1;
        }
        slice(&to_orig, to_start, to_end)
    }

    /// `path.win32.isAbsolute(path)`.
    pub fn is_absolute(path: &str) -> bool {
        let path = units(path);
        let len = path.len();
        if len == 0 {
            return false;
        }
        let code = path[0];
        is_path_separator(code)
            // Possible device root
            || (len > 2 && is_windows_device_root(code) && path[1] == COLON && is_path_separator(path[2]))
    }
}

/// `path.posix`.
pub mod posix {
    use super::*;

    /// `path.posix.resolve(...paths)`. `cwd` is `process.cwd()`.
    pub fn resolve(paths: &[&str], cwd: &str) -> String {
        let mut resolved_path: Vec<u16> = Vec::new();
        let mut resolved_absolute = false;

        for path in paths.iter().rev() {
            if resolved_absolute {
                break;
            }
            let path = units(path);
            // Skip empty entries
            if path.is_empty() {
                continue;
            }
            resolved_absolute = path[0] == SLASH;
            let mut joined = path;
            joined.push(SLASH);
            joined.extend_from_slice(&resolved_path);
            resolved_path = joined;
        }

        if !resolved_absolute {
            let cwd = units(cwd);
            resolved_absolute = at(&cwd, 0) == Some(SLASH);
            let mut joined = cwd;
            joined.push(SLASH);
            joined.extend_from_slice(&resolved_path);
            resolved_path = joined;
        }

        // At this point the path should be resolved to a full absolute path, but
        // handle relative paths to be safe (might happen when process.cwd() fails)

        // Normalize the path
        let resolved_path = normalize_string(&resolved_path, !resolved_absolute, SLASH, is_posix_path_separator);

        if resolved_absolute {
            return format!("/{}", text(&resolved_path));
        }
        if resolved_path.is_empty() {
            ".".into()
        } else {
            text(&resolved_path)
        }
    }

    /// `path.posix.relative(from, to)`.
    pub fn relative(from: &str, to: &str, cwd: &str) -> String {
        if from == to {
            return String::new();
        }

        // Trim leading forward slashes.
        let from = units(&resolve(&[from], cwd));
        let to = units(&resolve(&[to], cwd));

        if from == to {
            return String::new();
        }

        let from_start = 1;
        let from_end = from.len();
        let from_len = from_end.saturating_sub(from_start);
        let to_start = 1;
        let to_len = to.len().saturating_sub(to_start);

        // Compare paths to find the longest common path from root
        let length = from_len.min(to_len);
        let mut last_common_sep: i64 = -1;
        let mut i = 0;
        while i < length {
            let from_code = from[from_start + i];
            if Some(from_code) != at(&to, to_start + i) {
                break;
            } else if from_code == SLASH {
                last_common_sep = i as i64;
            }
            i += 1;
        }
        let slice = |units: &[u16], start: usize| -> String {
            if start >= units.len() {
                String::new()
            } else {
                text(&units[start..])
            }
        };
        if i == length {
            if to_len > length {
                if at(&to, to_start + i) == Some(SLASH) {
                    // We get here if `from` is the exact base path for `to`.
                    // For example: from='/foo/bar'; to='/foo/bar/baz'
                    return slice(&to, to_start + i + 1);
                }
                if i == 0 {
                    // We get here if `from` is the root
                    // For example: from='/'; to='/foo'
                    return slice(&to, to_start + i);
                }
            } else if from_len > length {
                if at(&from, from_start + i) == Some(SLASH) {
                    // We get here if `to` is the exact base path for `from`.
                    // For example: from='/foo/bar/baz'; to='/foo/bar'
                    last_common_sep = i as i64;
                } else if i == 0 {
                    // We get here if `to` is the root.
                    // For example: from='/foo/bar'; to='/'
                    last_common_sep = 0;
                }
            }
        }

        let mut out = String::new();
        // Generate the relative path based on the path difference between `to`
        // and `from`.
        let mut i = (from_start as i64 + last_common_sep + 1) as usize;
        while i <= from_end {
            if i == from_end || from[i] == SLASH {
                out.push_str(if out.is_empty() { ".." } else { "/.." });
            }
            i += 1;
        }

        // Lastly, append the rest of the destination (`to`) path that comes after
        // the common path parts.
        format!("{out}{}", slice(&to, (to_start as i64 + last_common_sep) as usize))
    }

    /// `path.posix.isAbsolute(path)`.
    pub fn is_absolute(path: &str) -> bool {
        path.starts_with('/')
    }
}

/// `process.cwd()` as text.
pub fn process_cwd() -> String {
    std::env::current_dir().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `path.relative(from, to)` of the system the launcher runs on, with the process's current folder.
pub fn relative(from: &str, to: &str) -> String {
    if cfg!(windows) {
        win32::relative(from, to, &process_cwd(), &|name| std::env::var(name).ok())
    } else {
        posix::relative(from, to, &process_cwd())
    }
}

/// `path.resolve(...paths)` of the system the launcher runs on.
pub fn resolve(paths: &[&str]) -> String {
    if cfg!(windows) {
        win32::resolve(paths, &process_cwd(), &|name| std::env::var(name).ok())
    } else {
        posix::resolve(paths, &process_cwd())
    }
}

/// `path.isAbsolute(path)` of the system the launcher runs on.
pub fn is_absolute(path: &str) -> bool {
    if cfg!(windows) {
        win32::is_absolute(path)
    } else {
        posix::is_absolute(path)
    }
}

// ---- join, normalize, extname, basename, dirname, and both flavours as a value ----
// (From ppo-replays' copy, which ppo-dolphin-base's and ppo-brawl-assets' agreed with:
// tests/golden/node_path.json has the union of their cases.)

/// `path.win32` or `path.posix`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Win32,
    Posix,
}

impl Flavor {
    /// `path` itself: win32 on Windows, posix elsewhere.
    pub const fn native() -> Self {
        if cfg!(windows) {
            Flavor::Win32
        } else {
            Flavor::Posix
        }
    }

    /// `path.sep`.
    pub fn sep(self) -> char {
        match self {
            Flavor::Win32 => '\\',
            Flavor::Posix => '/',
        }
    }

    /// `path.delimiter`.
    pub fn delimiter(self) -> &'static str {
        match self {
            Flavor::Win32 => ";",
            Flavor::Posix => ":",
        }
    }
}

/// `path.delimiter`.
pub fn delimiter() -> &'static str {
    Flavor::native().delimiter()
}

/// `path.normalize(path)`.
pub fn normalize(path: &str) -> String {
    Flavor::native().normalize(path)
}

pub fn sep() -> char {
    Flavor::native().sep()
}

pub fn join(parts: &[&str]) -> String {
    Flavor::native().join(parts)
}


pub fn extname(path: &str) -> String {
    Flavor::native().extname(path)
}

pub fn basename(path: &str) -> String {
    Flavor::native().basename(path)
}

pub fn dirname(path: &str) -> String {
    Flavor::native().dirname(path)
}

/// `process.cwd()`, and on Windows a drive's own working folder (`process.env["=D:"]`).
pub struct Cwd {
    pub cwd: String,
    pub of_drive: Box<dyn Fn(&str) -> Option<String>>,
}

impl Cwd {
    pub fn of_process() -> Self {
        Cwd {
            cwd: std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            of_drive: Box::new(|device| std::env::var(format!("={device}")).ok().filter(|v| !v.is_empty())),
        }
    }

    pub fn fixed(cwd: &str) -> Self {
        Cwd { cwd: cwd.to_string(), of_drive: Box::new(|_| None) }
    }

    /// The working folder of a drive by its variable's name ("=C:"), as ppo-common's `resolve` asks.
    fn drive(&self, name: &str) -> Option<String> {
        (self.of_drive)(name.strip_prefix('=').unwrap_or(name))
    }
}

type W = Vec<u16>;

fn win32_root(path: &[u16]) -> (W, usize, bool, bool) {
    let len = path.len();
    let mut root_end = 0;
    let mut device: W = Vec::new();
    let mut is_absolute = false;
    let mut unc_only = false;
    let code = path[0];
    if len == 1 {
        if is_path_separator(code) {
            root_end = 1;
            is_absolute = true;
        }
    } else if is_path_separator(code) {
        // Possible UNC root
        is_absolute = true;
        if is_path_separator(path[1]) {
            let mut j = 2;
            let mut last = j;
            while j < len && !is_path_separator(path[j]) {
                j += 1;
            }
            if j < len && j != last {
                let first_part = path[last..j].to_vec();
                last = j;
                while j < len && is_path_separator(path[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_path_separator(path[j]) {
                        j += 1;
                    }
                    if j == len || j != last {
                        // A UNC root
                        device = vec![BACKSLASH, BACKSLASH];
                        device.extend_from_slice(&first_part);
                        device.push(BACKSLASH);
                        device.extend_from_slice(&path[last..j]);
                        root_end = j;
                        unc_only = j == len;
                    }
                }
            }
        } else {
            root_end = 1;
        }
    } else if is_windows_device_root(code) && path[1] == COLON {
        // Possible device root
        device = path[..2].to_vec();
        root_end = 2;
        if len > 2 && is_path_separator(path[2]) {
            is_absolute = true;
            root_end = 3;
        }
    }
    (device, root_end, is_absolute, unc_only)
}

fn win32_normalize(path: &[u16]) -> W {
    let len = path.len();
    if len == 0 {
        return vec![DOT];
    }
    if len == 1 {
        return if is_posix_path_separator(path[0]) { vec![BACKSLASH] } else { path.to_vec() };
    }
    let (device, root_end, is_absolute, unc_only) = win32_root(path);
    if unc_only {
        // The root alone: nothing is left to normalize.
        let mut out = device;
        out.push(BACKSLASH);
        return out;
    }
    let mut tail =
        if root_end < len { normalize_string(&path[root_end..], !is_absolute, BACKSLASH, is_path_separator) } else { Vec::new() };
    if tail.is_empty() && !is_absolute {
        tail = vec![DOT];
    }
    if !tail.is_empty() && is_path_separator(path[len - 1]) {
        tail.push(BACKSLASH);
    }
    if !is_absolute && device.is_empty() && path.contains(&COLON) {
        // A path that was not absolute must not become something Windows takes as one
        // (CVE-2024-36139).
        let dot_tail = |tail: &[u16]| {
            let mut out = vec![DOT, BACKSLASH];
            out.extend_from_slice(tail);
            out
        };
        if tail.len() >= 2 && is_windows_device_root(tail[0]) && tail[1] == COLON {
            return dot_tail(&tail);
        }
        let mut index = path.iter().position(|&u| u == COLON);
        while let Some(at) = index {
            if at == len - 1 || is_path_separator(path[at + 1]) {
                return dot_tail(&tail);
            }
            index = path[at + 1..].iter().position(|&u| u == COLON).map(|p| p + at + 1);
        }
    }
    let mut out = device.clone();
    if is_absolute {
        out.push(BACKSLASH);
    }
    out.extend_from_slice(&tail);
    out
}

fn posix_normalize(path: &[u16]) -> W {
    if path.is_empty() {
        return vec![DOT];
    }
    let is_absolute = path[0] == SLASH;
    let trailing_separator = path[path.len() - 1] == SLASH;
    let mut out = normalize_string(path, !is_absolute, SLASH, is_posix_path_separator);
    if out.is_empty() {
        if is_absolute {
            return vec![SLASH];
        }
        return if trailing_separator { vec![DOT, SLASH] } else { vec![DOT] };
    }
    if trailing_separator {
        out.push(SLASH);
    }
    if is_absolute {
        out.insert(0, SLASH);
    }
    out
}

impl Flavor {
    fn is_sep(self) -> fn(u16) -> bool {
        match self {
            Flavor::Win32 => is_path_separator,
            Flavor::Posix => is_posix_path_separator,
        }
    }

    /// `path.join(...parts)`.
    pub fn join(self, parts: &[&str]) -> String {
        let mut joined: Option<W> = None;
        let mut first_part: W = Vec::new();
        let separator = self.sep() as u16;
        for part in parts {
            if part.is_empty() {
                continue;
            }
            match &mut joined {
                None => {
                    first_part = units(part);
                    joined = Some(first_part.clone());
                }
                Some(joined) => {
                    joined.push(separator);
                    joined.extend(part.encode_utf16());
                }
            }
        }
        let Some(mut joined) = joined else {
            return ".".into();
        };
        match self {
            Flavor::Posix => text(&posix_normalize(&joined)),
            Flavor::Win32 => {
                // The joined path must not start with two slashes (normalize would take it for a UNC
                // path), unless the first part clearly is one: exactly two slashes, then something else.
                let mut needs_replace = true;
                let mut slash_count = 0;
                if is_path_separator(first_part[0]) {
                    slash_count += 1;
                    let first_len = first_part.len();
                    if first_len > 1 && is_path_separator(first_part[1]) {
                        slash_count += 1;
                        if first_len > 2 {
                            if is_path_separator(first_part[2]) {
                                slash_count += 1;
                            } else {
                                needs_replace = false;
                            }
                        }
                    }
                }
                if needs_replace {
                    while slash_count < joined.len() && is_path_separator(joined[slash_count]) {
                        slash_count += 1;
                    }
                    if slash_count >= 2 {
                        let mut replaced = vec![BACKSLASH];
                        replaced.extend_from_slice(&joined[slash_count..]);
                        joined = replaced;
                    }
                }
                text(&win32_normalize(&joined))
            }
        }
    }

    /// `path.normalize(path)`.
    pub fn normalize(self, path: &str) -> String {
        match self {
            Flavor::Win32 => text(&win32_normalize(&units(path))),
            Flavor::Posix => text(&posix_normalize(&units(path))),
        }
    }

    /// `path.resolve(...parts)` (ppo-common's).
    pub fn resolve(self, parts: &[&str], cwd: &Cwd) -> String {
        match self {
            Flavor::Win32 => win32::resolve(parts, &cwd.cwd, &|name| cwd.drive(name)),
            Flavor::Posix => posix::resolve(parts, &cwd.cwd),
        }
    }

    /// `path.relative(from, to)` (ppo-common's).
    pub fn relative(self, from: &str, to: &str, cwd: &Cwd) -> String {
        match self {
            Flavor::Win32 => win32::relative(from, to, &cwd.cwd, &|name| cwd.drive(name)),
            Flavor::Posix => posix::relative(from, to, &cwd.cwd),
        }
    }

    /// `path.isAbsolute(path)` (ppo-common's).
    pub fn is_absolute(self, path: &str) -> bool {
        match self {
            Flavor::Win32 => win32::is_absolute(path),
            Flavor::Posix => posix::is_absolute(path),
        }
    }

    /// `path.extname(path)`.
    pub fn extname(self, path: &str) -> String {
        let path = units(path);
        let is_sep = self.is_sep();
        let mut start = 0usize;
        let mut start_dot: isize = -1;
        let mut start_part: isize = 0;
        let mut end: isize = -1;
        let mut matched_slash = true;
        // What was seen before the first dot and after any path separator.
        let mut pre_dot_state = 0;
        if self == Flavor::Win32 && path.len() >= 2 && path[1] == COLON && is_windows_device_root(path[0]) {
            start = 2;
            start_part = 2;
        }
        let mut i = path.len() as isize - 1;
        while i >= start as isize {
            let code = path[i as usize];
            if is_sep(code) {
                // A separator that is not one of those at the end: stop.
                if !matched_slash {
                    start_part = i + 1;
                    break;
                }
                i -= 1;
                continue;
            }
            if end == -1 {
                // The first non-separator: the end of the extension.
                matched_slash = false;
                end = i + 1;
            }
            if code == DOT {
                if start_dot == -1 {
                    start_dot = i;
                } else if pre_dot_state != 1 {
                    pre_dot_state = 1;
                }
            } else if start_dot != -1 {
                // Something that is neither a dot nor a separator before the dot.
                pre_dot_state = -1;
            }
            i -= 1;
        }
        if start_dot == -1
            || end == -1
            || pre_dot_state == 0
            // The (right-most) trimmed path component is exactly '..'
            || (pre_dot_state == 1 && start_dot == end - 1 && start_dot == start_part + 1)
        {
            return String::new();
        }
        text(&path[start_dot as usize..end as usize])
    }

    /// `path.basename(path)`.
    pub fn basename(self, path: &str) -> String {
        let path = units(path);
        let is_sep = self.is_sep();
        let mut start = 0usize;
        let mut end: isize = -1;
        let mut matched_slash = true;
        if self == Flavor::Win32 && path.len() >= 2 && is_windows_device_root(path[0]) && path[1] == COLON {
            start = 2;
        }
        let mut i = path.len() as isize - 1;
        while i >= start as isize {
            if is_sep(path[i as usize]) {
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
        text(&path[start..end as usize])
    }

    /// `path.dirname(path)`.
    pub fn dirname(self, path: &str) -> String {
        let path = units(path);
        let len = path.len();
        if len == 0 {
            return ".".into();
        }
        match self {
            Flavor::Posix => {
                let has_root = path[0] == SLASH;
                let mut end: isize = -1;
                let mut matched_slash = true;
                let mut i = len as isize - 1;
                while i >= 1 {
                    if path[i as usize] == SLASH {
                        if !matched_slash {
                            end = i;
                            break;
                        }
                    } else {
                        // We saw the first non-path separator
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
                text(&path[..end as usize])
            }
            Flavor::Win32 => {
                let mut root_end: isize = -1;
                let mut offset = 0usize;
                let code = path[0];
                if len == 1 {
                    // `path` contains just a path separator, exit early to avoid unnecessary work or a dot.
                    return if is_path_separator(code) { text(&path) } else { ".".into() };
                }
                // Try to match a root
                if is_path_separator(code) {
                    // Possible UNC root
                    root_end = 1;
                    offset = 1;
                    if is_path_separator(path[1]) {
                        // Matched double path separator at beginning
                        let mut j = 2;
                        let mut last = j;
                        // Match 1 or more non-path separators
                        while j < len && !is_path_separator(path[j]) {
                            j += 1;
                        }
                        if j < len && j != last {
                            // Matched!
                            last = j;
                            // Match 1 or more path separators
                            while j < len && is_path_separator(path[j]) {
                                j += 1;
                            }
                            if j < len && j != last {
                                // Matched!
                                last = j;
                                // Match 1 or more non-path separators
                                while j < len && !is_path_separator(path[j]) {
                                    j += 1;
                                }
                                if j == len {
                                    // We matched a UNC root only
                                    return text(&path);
                                }
                                if j != last {
                                    // We matched a UNC root with leftovers. Offset by 1 to include the
                                    // separator after the UNC root to treat it as a "normal root" on top
                                    // of a (UNC) root
                                    root_end = j as isize + 1;
                                    offset = j + 1;
                                }
                            }
                        }
                    }
                // Possible device root
                } else if is_windows_device_root(code) && path[1] == COLON {
                    root_end = if len > 2 && is_path_separator(path[2]) { 3 } else { 2 };
                    offset = root_end as usize;
                }
                let mut end: isize = -1;
                let mut matched_slash = true;
                let mut i = len as isize - 1;
                while i >= offset as isize {
                    if is_path_separator(path[i as usize]) {
                        if !matched_slash {
                            end = i;
                            break;
                        }
                    } else {
                        // We saw the first non-path separator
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
                text(&path[..end as usize])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn windows_drive_relative_paths_use_the_drives_own_folder() {
        let drive = |name: &str| if name == "=D:" { Some("D:\\games\\brawl".to_owned()) } else { None };
        assert_eq!(win32::resolve(&["D:replays"], "C:\\Users\\a", &drive), "D:\\games\\brawl\\replays");
        // No folder remembered for the drive: the process's, when it is on that drive, else the root.
        assert_eq!(win32::resolve(&["C:replays"], "C:\\Users\\a", &none), "C:\\Users\\a\\replays");
        assert_eq!(win32::resolve(&["E:replays"], "C:\\Users\\a", &none), "E:\\replays");
        assert_eq!(win32::resolve(&["replays", "..", "x"], "C:\\Users\\a", &none), "C:\\Users\\a\\x");
        assert_eq!(win32::resolve(&["\\\\server\\share\\a", "..\\b"], "C:\\", &none), "\\\\server\\share\\b");
        assert_eq!(win32::resolve(&["/a/b", "c:/x"], "C:\\w", &none), "c:\\x");
    }

    #[test]
    fn the_documented_examples() {
        assert_eq!(
            win32::relative("C:\\orandea\\test\\aaa", "C:\\orandea\\impl\\bbb", "C:\\", &none),
            "..\\..\\impl\\bbb"
        );
        assert_eq!(posix::relative("/data/orandea/test/aaa", "/data/orandea/impl/bbb", "/"), "../../impl/bbb");
        assert_eq!(posix::resolve(&["/foo/bar", "./baz"], "/"), "/foo/bar/baz");
        assert_eq!(
            posix::resolve(&["wwwroot", "static_files/png/", "../gif/image.gif"], "/home/a"),
            "/home/a/wwwroot/static_files/gif/image.gif"
        );
        assert!(win32::is_absolute("//server"));
        assert!(win32::is_absolute("C:/foo/.."));
        assert!(!win32::is_absolute("C:foo"));
        assert!(!win32::is_absolute("bar\\baz"));
        assert!(posix::is_absolute("/foo"));
        assert!(!posix::is_absolute("C:\\foo"));
    }
}

#[cfg(test)]
mod flavor_tests {
    use super::*;

    #[test]
    fn joins_and_resolves_as_node_does() {
        let cwd = Cwd::fixed("C:\\work");
        let win = Flavor::Win32;
        assert_eq!(win.join(&["C:/Users/a", "Replays"]), "C:\\Users\\a\\Replays");
        assert_eq!(win.join(&["C:", "Users", "player"]), "C:\\Users\\player");
        assert_eq!(win.resolve(&["/Documents/Brawl Online"], &cwd), "C:\\Documents\\Brawl Online");
        assert_eq!(win.resolve(&["D:\\more\\..\\x\\"], &cwd), "D:\\x");
        assert_eq!(win.relative("C:\\a\\b", "C:\\a\\b\\c\\d.brep", &cwd), "c\\d.brep");
        assert_eq!(win.relative("C:\\a\\b", "C:\\a\\x", &cwd), "..\\x");
        assert_eq!(win.relative("C:\\a", "D:\\a", &cwd), "D:\\a");
        assert_eq!(win.extname("a.BREP"), ".BREP");
        assert_eq!(win.extname(".brep"), "");
        assert_eq!(win.basename("C:\\r\\2026-10-20 1635 Room.brep"), "2026-10-20 1635 Room.brep");
        let posix = Flavor::Posix;
        let cwd = Cwd::fixed("/home/p");
        assert_eq!(posix.join(&["/a/", "../b", "c.brep"]), "/b/c.brep");
        assert_eq!(posix.resolve(&["x", "../y"], &cwd), "/home/p/y");
        assert_eq!(posix.relative("/a/b", "/a/c/d", &cwd), "../c/d");
        assert_eq!(posix.basename("/a/b\\c.brep"), "b\\c.brep");
    }

    /// tests/golden/node_path.json (node_path.golden.ts): Node 20.19.1's answers for the union of the
    /// paths ppo-replays and ppo-dolphin-base were checked with, both flavours.
    #[test]
    fn golden_node_path() {
        use serde_json::{json, Value};
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/node_path.json")).unwrap();
        let mut failures = Vec::new();
        for (name, p) in [("win32", Flavor::Win32), ("posix", Flavor::Posix)] {
            let head = &golden[format!("{name}_cwd")][0];
            crate::assert_json_eq!(head["sep"], json!(p.sep().to_string()));
            crate::assert_json_eq!(head["delimiter"], json!(p.delimiter()));
            let drives = head["drives"].clone();
            let cwd = Cwd { cwd: head["cwd"].as_str().unwrap().to_string(), of_drive: Box::new(move |device| drives[device].as_str().map(str::to_string)) };
            for case in golden[format!("{name}_one")].as_array().unwrap() {
                let x = case[0].as_str().unwrap();
                let ours = json!([x, p.normalize(x), p.is_absolute(x), p.extname(x), p.basename(x), p.dirname(x), p.resolve(&[x], &cwd)]);
                if &ours != case {
                    failures.push(format!("{name} {ours} != {case}"));
                }
            }
            for case in golden[format!("{name}_pairs")].as_array().unwrap() {
                let (a, b) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
                if json!(p.relative(a, b, &cwd)) != case[2] {
                    failures.push(format!("{name} relative({a:?}, {b:?}) = {:?} != {}", p.relative(a, b, &cwd), case[2]));
                }
            }
            for case in golden[format!("{name}_lists")].as_array().unwrap() {
                let list: Vec<&str> = case[0].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
                if json!(p.join(&list)) != case[1] {
                    failures.push(format!("{name} join({list:?}) = {:?} != {}", p.join(&list), case[1]));
                }
                if json!(p.resolve(&list, &cwd)) != case[2] {
                    failures.push(format!("{name} resolve({list:?}) = {:?} != {}", p.resolve(&list, &cwd), case[2]));
                }
            }
        }
        assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
    }
}