//! Linux: the XDG rules as Chromium applies them (base/nix/xdg_util.cc, base/base_paths_posix.cc,
//! base/files/file_util_posix.cc, chrome/common/chrome_paths_linux.cc, and the xdg-user-dirs lookup
//! in base/third_party/xdg_user_dirs/xdg_user_dir_lookup.cc). Paths are text with "/" here, so the
//! rules are tested on any system.
//!
//! Not compared with a running program on Linux (see the [`super`] docs).

use super::SystemPaths;
use std::path::PathBuf;

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;
/// Reads a file's bytes by its path; `None` when it cannot be opened.
type ReadFile<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// `FilePath::Append` on POSIX.
fn append(base: &str, component: &str) -> String {
    if base.is_empty() {
        component.to_string()
    } else if base.ends_with('/') {
        format!("{base}{component}")
    } else {
        format!("{base}/{component}")
    }
}

/// `FilePath::StripTrailingSeparators`: "/" itself stays, and so does a leading "//".
fn strip_trailing_separators(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    // The first character is never stripped; of a leading "//" the second is kept too.
    let start = if bytes.len() >= 2 && bytes[0] == b'/' && bytes[1] == b'/' && bytes.get(2) != Some(&b'/') { 2 } else { 1 };
    while end > start && bytes[end - 1] == b'/' {
        end -= 1;
    }
    path[..end].to_string()
}

/// `base::GetTempDir`: TMPDIR when it is set (even to nothing), else /tmp.
pub fn temp_dir(env: Env) -> String {
    env("TMPDIR").unwrap_or_else(|| "/tmp".to_string())
}

/// `base::GetHomeDir`: HOME, else the temporary folder.
pub fn home_dir(env: Env) -> String {
    match env("HOME").filter(|home| !home.is_empty()) {
        Some(home) => home,
        None => temp_dir(env),
    }
}

/// `base::nix::GetXDGDirectory(env, name, fallback)`.
pub fn xdg_directory(env: Env, env_name: &str, fallback_dir: &str) -> String {
    let path = match env(env_name).filter(|value| !value.is_empty()) {
        Some(value) => value,
        None => append(&home_dir(env), fallback_dir),
    };
    strip_trailing_separators(&path)
}

/// `xdg_user_dir_lookup_with_fallback(type, NULL)`: the folder `XDG_<type>_DIR` names in
/// user-dirs.dirs. The file is read as the C code reads it: lines of at most 511 bytes, the last
/// line that names the folder wins.
fn xdg_user_dir_from_config(kind: &str, env: Env, read_file: ReadFile) -> Option<Vec<u8>> {
    let home_dir = env("HOME")?;
    let config_file = match env("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        Some(config_home) => format!("{config_home}/user-dirs.dirs"),
        None => format!("{home_dir}/.config/user-dirs.dirs"),
    };
    let content = read_file(&config_file)?;
    let mut user_dir: Option<Vec<u8>> = None;
    for line in fgets_lines(&content, 512) {
        // Remove newline at end
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        // The buffer is a C string: it ends at its first NUL.
        let line = &line[..line.iter().position(|c| *c == 0).unwrap_or(line.len())];
        let skip_blanks = |p: &[u8]| -> usize { p.iter().take_while(|c| **c == b' ' || **c == b'\t').count() };
        let mut p = &line[skip_blanks(line)..];
        let Some(rest) = p.strip_prefix(b"XDG_") else { continue };
        let Some(rest) = rest.strip_prefix(kind.as_bytes()) else { continue };
        let Some(rest) = rest.strip_prefix(b"_DIR") else { continue };
        p = &rest[skip_blanks(rest)..];
        let Some(rest) = p.strip_prefix(b"=") else { continue };
        p = &rest[skip_blanks(rest)..];
        let Some(rest) = p.strip_prefix(b"\"") else { continue };
        p = rest;
        let mut dir: Vec<u8> = Vec::new();
        if let Some(rest) = p.strip_prefix(b"$HOME/") {
            p = rest;
            dir.extend_from_slice(home_dir.as_bytes());
            dir.push(b'/');
        } else if p.first() != Some(&b'/') {
            continue;
        }
        let mut i = 0;
        while i < p.len() && p[i] != b'"' {
            if p[i] == b'\\' && i + 1 < p.len() {
                i += 1;
            }
            dir.push(p[i]);
            i += 1;
        }
        user_dir = Some(dir);
    }
    user_dir
}

/// The pieces `fgets(buffer, size, file)` reads one after another.
fn fgets_lines(content: &[u8], size: usize) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        let limit = rest.len().min(size - 1);
        let end = rest[..limit].iter().position(|c| *c == b'\n').map_or(limit, |at| at + 1);
        lines.push(&rest[..end]);
        rest = &rest[end..];
    }
    lines
}

/// `xdg_user_dir_lookup(type)`: the configured folder, else `~/Desktop` for the desktop and the home
/// folder itself for every other kind (`/tmp` without HOME).
pub fn xdg_user_dir_lookup(kind: &str, env: Env, read_file: ReadFile) -> String {
    if let Some(dir) = xdg_user_dir_from_config(kind, env, read_file) {
        return String::from_utf8_lossy(&dir).into_owned();
    }
    let Some(home_dir) = env("HOME") else {
        return "/tmp".to_string();
    };
    // Special case desktop for historical compatibility
    if kind == "DESKTOP" {
        return format!("{home_dir}/Desktop");
    }
    home_dir
}

/// `base::nix::GetXDGUserDirectory(dir_name, fallback)`. The lookup always answers, so the fallback
/// name is never used.
pub fn xdg_user_directory(kind: &str, env: Env, read_file: ReadFile) -> String {
    strip_trailing_separators(&xdg_user_dir_lookup(kind, env, read_file))
}

/// chrome's GetUserMediaDirectory: the user's folder, unless it is the home folder or the desktop:
/// then `~/<fallback>`.
fn user_media_directory(kind: &str, fallback_name: &str, env: Env, read_file: ReadFile) -> String {
    let result = xdg_user_directory(kind, env, read_file);
    let home = home_dir(env);
    if result != home && result != xdg_user_directory("DESKTOP", env, read_file) {
        return result;
    }
    append(&home, fallback_name)
}

pub fn system_paths(env: Env, read_file: ReadFile, exe: PathBuf) -> SystemPaths {
    SystemPaths {
        home: PathBuf::from(home_dir(env)),
        // DIR_APP_DATA on Linux.
        app_data: PathBuf::from(xdg_directory(env, "XDG_CONFIG_HOME", ".config")),
        temp: PathBuf::from(temp_dir(env)),
        desktop: PathBuf::from(xdg_user_directory("DESKTOP", env, read_file)),
        documents: PathBuf::from(xdg_user_directory("DOCUMENTS", env, read_file)),
        downloads: PathBuf::from(xdg_user_directory("DOWNLOAD", env, read_file)),
        videos: PathBuf::from(user_media_directory("VIDEOS", "Videos", env, read_file)),
        exe,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    fn paths(pairs: &'static [(&'static str, &'static str)], file: Option<(&'static str, &'static str)>) -> SystemPaths {
        let read = move |path: &str| file.filter(|(name, _)| *name == path).map(|(_, text)| text.as_bytes().to_vec());
        system_paths(&env_of(pairs), &read, PathBuf::from("/tmp/.mount_Brawl/brawl-online"))
    }

    fn text(path: &PathBuf) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn without_user_dirs_the_folders_are_the_home_folder_s() {
        let p = paths(&[("HOME", "/home/deck")], None);
        assert_eq!(text(&p.home), "/home/deck");
        assert_eq!(text(&p.app_data), "/home/deck/.config");
        assert_eq!(text(&p.temp), "/tmp");
        assert_eq!(text(&p.desktop), "/home/deck/Desktop");
        // xdg_user_dir_lookup answers the home folder itself for a folder that is not configured.
        assert_eq!(text(&p.documents), "/home/deck");
        assert_eq!(text(&p.downloads), "/home/deck");
        // A media folder that is the home folder becomes ~/Videos.
        assert_eq!(text(&p.videos), "/home/deck/Videos");
    }

    #[test]
    fn user_dirs_dirs_names_the_folders() {
        const FILE: &str = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\nXDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\n  XDG_DOCUMENTS_DIR = \"/data/My \\\"Docs\\\"/\"\nXDG_VIDEOS_DIR=\"$HOME/Videos/\"\nXDG_MUSIC_DIR=\"relative\"\nXDG_PICTURES_DIR=$HOME/Pictures\n";
        let p = paths(&[("HOME", "/home/deck")], Some(("/home/deck/.config/user-dirs.dirs", FILE)));
        assert_eq!(text(&p.desktop), "/home/deck/Schreibtisch");
        assert_eq!(text(&p.downloads), "/home/deck/Downloads");
        assert_eq!(text(&p.documents), "/data/My \"Docs\"");
        assert_eq!(text(&p.videos), "/home/deck/Videos");
    }

    #[test]
    fn xdg_config_home_moves_app_data_and_the_user_dirs_file() {
        const FILE: &str = "XDG_VIDEOS_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"/first\"\nXDG_DOWNLOAD_DIR=\"/last\"\n";
        let p = paths(&[("HOME", "/home/deck"), ("XDG_CONFIG_HOME", "/cfg/"), ("TMPDIR", "/var/tmp/")], Some(("/cfg//user-dirs.dirs", FILE)));
        assert_eq!(text(&p.app_data), "/cfg");
        assert_eq!(text(&p.temp), "/var/tmp/");
        // The last line that names a folder wins.
        assert_eq!(text(&p.downloads), "/last");
        // Videos on the desktop: ~/Videos instead.
        assert_eq!(text(&p.videos), "/home/deck/Videos");
    }

    #[test]
    fn without_home_everything_is_the_temporary_folder() {
        let p = paths(&[], None);
        assert_eq!(text(&p.home), "/tmp");
        assert_eq!(text(&p.app_data), "/tmp/.config");
        assert_eq!(text(&p.desktop), "/tmp");
        assert_eq!(text(&p.documents), "/tmp");
        assert_eq!(text(&p.videos), "/tmp/Videos");
    }

    #[test]
    fn strips_separators_as_filepath_does() {
        assert_eq!(strip_trailing_separators("/a/b//"), "/a/b");
        assert_eq!(strip_trailing_separators("/"), "/");
        assert_eq!(strip_trailing_separators("//"), "//");
        assert_eq!(strip_trailing_separators("///"), "/");
        assert_eq!(strip_trailing_separators(""), "");
        assert_eq!(append("/a/", "b"), "/a/b");
        assert_eq!(append("/a", "b"), "/a/b");
    }
}
