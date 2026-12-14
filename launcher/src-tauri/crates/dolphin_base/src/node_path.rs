//! Node's `path` module (lib/path.js of Node 20, the launcher's Electron) for src/dolphin's ports:
//! ppo-common's (`ppo_common::node_path`), given on here in the shape this crate's users call it
//! (`sep()` as a `&str`, `resolve_from` and `relative_from` with the working folders given).
//!
//! The free functions are the running platform's (`path.join` ...); [`Flavor`] gives either.

use ppo_common::node_path as common;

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

    fn common(self) -> common::Flavor {
        match self {
            Flavor::Win32 => common::Flavor::Win32,
            Flavor::Posix => common::Flavor::Posix,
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
        self.common().delimiter()
    }

    pub fn join(self, parts: &[&str]) -> String {
        self.common().join(parts)
    }

    pub fn normalize(self, path: &str) -> String {
        self.common().normalize(path)
    }

    /// `path.resolve(...parts)` with the process's working folder given: `cwd` is `process.cwd()`,
    /// `drive_cwd` Windows' working folder of a drive (`process.env["=C:"]`, asked as "C:").
    pub fn resolve_from(self, parts: &[&str], cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
        match self {
            Flavor::Win32 => common::win32::resolve(parts, cwd, &|name| drive_cwd(name.strip_prefix('=').unwrap_or(name))),
            Flavor::Posix => common::posix::resolve(parts, cwd),
        }
    }

    pub fn dirname(self, path: &str) -> String {
        self.common().dirname(path)
    }

    pub fn basename(self, path: &str) -> String {
        self.common().basename(path)
    }

    pub fn relative_from(self, from: &str, to: &str, cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> String {
        match self {
            Flavor::Win32 => common::win32::relative(from, to, cwd, &|name| drive_cwd(name.strip_prefix('=').unwrap_or(name))),
            Flavor::Posix => common::posix::relative(from, to, cwd),
        }
    }

    pub fn is_absolute(self, path: &str) -> bool {
        self.common().is_absolute(path)
    }
}

/// `path.sep`.
pub fn sep() -> &'static str {
    Flavor::current().sep()
}

/// `path.delimiter`.
pub fn delimiter() -> &'static str {
    common::delimiter()
}

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    common::join(parts)
}

/// `path.normalize(path)`.
pub fn normalize(path: &str) -> String {
    common::normalize(path)
}

/// `path.resolve(...parts)`.
pub fn resolve(parts: &[&str]) -> String {
    common::resolve(parts)
}

/// `path.dirname(path)`.
pub fn dirname(path: &str) -> String {
    common::dirname(path)
}

/// `path.basename(path)`.
pub fn basename(path: &str) -> String {
    common::basename(path)
}

/// `path.relative(from, to)`.
pub fn relative(from: &str, to: &str) -> String {
    common::relative(from, to)
}

/// `path.isAbsolute(path)`.
pub fn is_absolute(path: &str) -> bool {
    common::is_absolute(path)
}
