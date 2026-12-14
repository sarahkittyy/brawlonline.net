//! Node's `path.relative`, `path.resolve` and `path.isAbsolute`, for Windows paths ([`win32`]) and
//! POSIX ones ([`posix`]), as in the launcher's Node (20.19, Electron 34): the same answers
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
