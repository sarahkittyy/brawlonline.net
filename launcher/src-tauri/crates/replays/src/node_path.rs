//! Node's `path` (lib/path.js of Node 20, the Electron launcher's), for the paths this module makes
//! and compares: `join`, `resolve`, `relative`, `isAbsolute`, `extname`, `basename`. Paths the
//! launcher makes are kept in settings and in replays.sqlite and shown on the page, so they are
//! made exactly as Node made them (`join("C:/Users/a", "Replays")` is `C:\Users\a\Replays`).
//! Not a file of the TypeScript.
//!
//! Strings are worked on as UTF-16 units, as Node does (`relative` lowercases and then cuts the
//! original at the lowercased string's indices).
//!
//! TODO(port): this belongs in ppo-common (Node's path) for the other crates.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Win32,
    Posix,
}

impl Flavor {
    /// `path` itself: win32 on Windows, posix elsewhere.
    pub fn native() -> Self {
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
}

pub fn sep() -> char {
    Flavor::native().sep()
}

pub fn join(parts: &[&str]) -> String {
    Flavor::native().join(parts)
}

/// `path.resolve(...parts)` (against the process's working folder).
pub fn resolve(parts: &[&str]) -> String {
    Flavor::native().resolve(parts, &Cwd::of_process())
}

pub fn relative(from: &str, to: &str) -> String {
    Flavor::native().relative(from, to, &Cwd::of_process())
}

pub fn is_absolute(path: &str) -> bool {
    Flavor::native().is_absolute(path)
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
}

type W = Vec<u16>;

const SLASH: u16 = b'/' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;
const COLON: u16 = b':' as u16;

fn w(s: &str) -> W {
    s.encode_utf16().collect()
}

fn s(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn is_path_separator(code: u16) -> bool {
    code == SLASH || code == BACKSLASH
}

fn is_posix_path_separator(code: u16) -> bool {
    code == SLASH
}

fn is_windows_device_root(code: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&code) || (b'a' as u16..=b'z' as u16).contains(&code)
}

fn last_index_of(units: &[u16], unit: u16) -> Option<usize> {
    units.iter().rposition(|&u| u == unit)
}

/// `s.toLowerCase()`.
fn to_lower(units: &[u16]) -> W {
    w(&s(units).to_lowercase())
}

/// Resolves . and .. elements in a path with directory names.
fn normalize_string(path: &[u16], allow_above_root: bool, separator: u16, is_sep: fn(u16) -> bool) -> W {
    let mut res: W = Vec::new();
    let mut last_segment_length: isize = 0;
    let mut last_slash: isize = -1;
    let mut dots: i32 = 0;
    let mut code: u16 = 0;
    let len = path.len() as isize;
    let mut i: isize = 0;
    while i <= len {
        if i < len {
            code = path[i as usize];
        } else if is_sep(code) {
            break;
        } else {
            code = SLASH;
        }

        if is_sep(code) {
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
                            Some(index) => {
                                res.truncate(index);
                                last_segment_length =
                                    res.len() as isize - 1 - last_index_of(&res, separator).map_or(-1, |x| x as isize);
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

/// The root of a win32 path: (device, where the root ends, absolute, a UNC root and nothing else).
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

fn win32_resolve(parts: &[W], cwd: &Cwd) -> W {
    let mut resolved_device: W = Vec::new();
    let mut resolved_tail: W = Vec::new();
    let mut resolved_absolute = false;

    let mut i = parts.len() as isize - 1;
    while i >= -1 {
        let path: W;
        if i >= 0 {
            path = parts[i as usize].clone();
            if path.is_empty() {
                i -= 1;
                continue;
            }
        } else if resolved_device.is_empty() {
            path = w(&cwd.cwd);
        } else {
            // A drive has its own working folder; the process's, or the drive's root, without one.
            let mut candidate = (cwd.of_drive)(&s(&resolved_device)).map(|p| w(&p)).unwrap_or_else(|| w(&cwd.cwd));
            let other_drive = to_lower(&candidate[..candidate.len().min(2)]) != to_lower(&resolved_device)
                && candidate.get(2) == Some(&BACKSLASH);
            if other_drive {
                candidate = resolved_device.clone();
                candidate.push(BACKSLASH);
            }
            path = candidate;
        }
        i -= 1;
        if path.is_empty() {
            continue;
        }

        let (device, root_end, is_absolute, _) = win32_root(&path);
        if !device.is_empty() {
            if !resolved_device.is_empty() {
                if to_lower(&device) != to_lower(&resolved_device) {
                    // Another device: not applicable.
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
    }

    let tail = normalize_string(&resolved_tail, !resolved_absolute, BACKSLASH, is_path_separator);
    let mut out = resolved_device;
    if resolved_absolute {
        out.push(BACKSLASH);
        out.extend_from_slice(&tail);
        out
    } else {
        out.extend_from_slice(&tail);
        if out.is_empty() {
            vec![DOT]
        } else {
            out
        }
    }
}

fn posix_resolve(parts: &[W], cwd: &Cwd) -> W {
    let mut resolved: W = Vec::new();
    let mut resolved_absolute = false;
    let mut i = parts.len() as isize - 1;
    while i >= -1 && !resolved_absolute {
        let path = if i >= 0 { parts[i as usize].clone() } else { w(&cwd.cwd) };
        i -= 1;
        if path.is_empty() {
            continue;
        }
        let mut next = path.clone();
        next.push(SLASH);
        next.extend_from_slice(&resolved);
        resolved = next;
        resolved_absolute = path[0] == SLASH;
    }
    let mut out = normalize_string(&resolved, !resolved_absolute, SLASH, is_posix_path_separator);
    if resolved_absolute {
        out.insert(0, SLASH);
        return out;
    }
    if out.is_empty() {
        vec![DOT]
    } else {
        out
    }
}

fn win32_relative(from: &[u16], to: &[u16], cwd: &Cwd) -> W {
    if from == to {
        return Vec::new();
    }
    let from_orig = win32_resolve(&[from.to_vec()], cwd);
    let to_orig = win32_resolve(&[to.to_vec()], cwd);
    if from_orig == to_orig {
        return Vec::new();
    }
    let from = to_lower(&from_orig);
    let to = to_lower(&to_orig);
    if from == to {
        return Vec::new();
    }

    // Trim any leading backslashes, and trailing ones (UNC paths only).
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

    // The longest common path from the root.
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

    let slice = |units: &[u16], start: usize, end: usize| -> W {
        let end = end.min(units.len());
        if start >= end {
            Vec::new()
        } else {
            units[start..end].to_vec()
        }
    };

    if i != length {
        // A mismatch before the first common separator: the original `to`.
        if last_common_sep == -1 {
            return to_orig;
        }
    } else {
        if to_len > length {
            if to.get(to_start + i) == Some(&BACKSLASH) {
                // `from` is the exact base path of `to`.
                return slice(&to_orig, to_start + i + 1, usize::MAX);
            }
            if i == 2 {
                // `from` is the device root.
                return slice(&to_orig, to_start + i, usize::MAX);
            }
        }
        if from_len > length {
            if from.get(from_start + i) == Some(&BACKSLASH) {
                // `to` is the exact base path of `from`.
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

    let mut out: W = Vec::new();
    let mut k = (from_start as isize + last_common_sep + 1) as usize;
    while k <= from_end {
        if k == from_end || from[k] == BACKSLASH {
            if !out.is_empty() {
                out.push(BACKSLASH);
            }
            out.extend_from_slice(&[DOT, DOT]);
        }
        k += 1;
    }

    let mut to_start = (to_start as isize + last_common_sep) as usize;
    if !out.is_empty() {
        out.extend_from_slice(&slice(&to_orig, to_start, to_end));
        return out;
    }
    if to_orig.get(to_start) == Some(&BACKSLASH) {
        to_start += 1;
    }
    slice(&to_orig, to_start, to_end)
}

fn posix_relative(from: &[u16], to: &[u16], cwd: &Cwd) -> W {
    if from == to {
        return Vec::new();
    }
    let from = posix_resolve(&[from.to_vec()], cwd);
    let to = posix_resolve(&[to.to_vec()], cwd);
    if from == to {
        return Vec::new();
    }
    let from_start = 1usize;
    let from_end = from.len();
    let from_len = from_end.saturating_sub(from_start);
    let to_start = 1usize;
    let to_len = to.len().saturating_sub(to_start);

    let length = from_len.min(to_len);
    let mut last_common_sep: isize = -1;
    let mut i = 0;
    while i < length {
        let from_code = from[from_start + i];
        if from_code != to[to_start + i] {
            break;
        } else if from_code == SLASH {
            last_common_sep = i as isize;
        }
        i += 1;
    }
    let tail = |start: usize| -> W { to.get(start..).map(|t| t.to_vec()).unwrap_or_default() };
    if i == length {
        if to_len > length {
            if to.get(to_start + i) == Some(&SLASH) {
                return tail(to_start + i + 1);
            }
            if i == 0 {
                return tail(to_start + i);
            }
        } else if from_len > length {
            if from.get(from_start + i) == Some(&SLASH) {
                last_common_sep = i as isize;
            } else if i == 0 {
                last_common_sep = 0;
            }
        }
    }
    let mut out: W = Vec::new();
    let mut k = (from_start as isize + last_common_sep + 1) as usize;
    while k <= from_end {
        if k == from_end || from[k] == SLASH {
            if !out.is_empty() {
                out.push(SLASH);
            }
            out.extend_from_slice(&[DOT, DOT]);
        }
        k += 1;
    }
    out.extend_from_slice(&tail((to_start as isize + last_common_sep) as usize));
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
                    first_part = w(part);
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
            Flavor::Posix => s(&posix_normalize(&joined)),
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
                s(&win32_normalize(&joined))
            }
        }
    }

    /// `path.normalize(path)`.
    pub fn normalize(self, path: &str) -> String {
        match self {
            Flavor::Win32 => s(&win32_normalize(&w(path))),
            Flavor::Posix => s(&posix_normalize(&w(path))),
        }
    }

    /// `path.resolve(...parts)`.
    pub fn resolve(self, parts: &[&str], cwd: &Cwd) -> String {
        let parts: Vec<W> = parts.iter().map(|p| w(p)).collect();
        match self {
            Flavor::Win32 => s(&win32_resolve(&parts, cwd)),
            Flavor::Posix => s(&posix_resolve(&parts, cwd)),
        }
    }

    /// `path.relative(from, to)`.
    pub fn relative(self, from: &str, to: &str, cwd: &Cwd) -> String {
        match self {
            Flavor::Win32 => s(&win32_relative(&w(from), &w(to), cwd)),
            Flavor::Posix => s(&posix_relative(&w(from), &w(to), cwd)),
        }
    }

    /// `path.isAbsolute(path)`.
    pub fn is_absolute(self, path: &str) -> bool {
        let units = w(path);
        match self {
            Flavor::Posix => units.first() == Some(&SLASH),
            Flavor::Win32 => match units.first() {
                None => false,
                Some(&code) => {
                    is_path_separator(code)
                        || (units.len() > 2 && is_windows_device_root(code) && units[1] == COLON && is_path_separator(units[2]))
                }
            },
        }
    }

    /// `path.extname(path)`.
    pub fn extname(self, path: &str) -> String {
        let path = w(path);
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
        s(&path[start_dot as usize..end as usize])
    }

    /// `path.basename(path)`.
    pub fn basename(self, path: &str) -> String {
        let path = w(path);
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
        s(&path[start..end as usize])
    }

    /// `path.dirname(path)`.
    pub fn dirname(self, path: &str) -> String {
        let path = w(path);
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
                s(&path[..end as usize])
            }
            Flavor::Win32 => {
                let mut root_end: isize = -1;
                let mut offset = 0usize;
                let code = path[0];
                if len == 1 {
                    // `path` contains just a path separator, exit early to avoid unnecessary work or a dot.
                    return if is_path_separator(code) { s(&path) } else { ".".into() };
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
                                    return s(&path);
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
                s(&path[..end as usize])
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
}
