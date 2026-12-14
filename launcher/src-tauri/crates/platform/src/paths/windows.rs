//! Windows: the shell's folders, as Chromium asks for them (base/base_paths_win.cc,
//! base/files/file_util_win.cc, chrome/common/chrome_paths_win.cc).

use super::SystemPaths;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::MAX_PATH;
use windows_sys::Win32::Storage::FileSystem::GetTempPathW;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Downloads, SHGetFolderPathW, SHGetKnownFolderPath, CSIDL_APPDATA, CSIDL_DESKTOPDIRECTORY, CSIDL_MYVIDEO, CSIDL_PERSONAL,
    CSIDL_PROFILE,
};

fn from_wide(buffer: &[u16]) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end]))
}

/// `SHGetFolderPath(NULL, csidl, NULL, SHGFP_TYPE_CURRENT, buffer)`.
fn folder_path(csidl: u32) -> Option<PathBuf> {
    let mut buffer = [0u16; MAX_PATH as usize];
    // SAFETY: the buffer is MAX_PATH characters, as the function asks.
    let result = unsafe { SHGetFolderPathW(std::ptr::null_mut(), csidl as i32, std::ptr::null_mut(), 0, buffer.as_mut_ptr()) };
    (result >= 0).then(|| from_wide(&buffer))
}

/// `base::GetTempDir`: GetTempPath without its closing separator.
fn temp_dir() -> Option<PathBuf> {
    let mut buffer = [0u16; MAX_PATH as usize + 1];
    // SAFETY: the buffer is longer than the length passed.
    let length = unsafe { GetTempPathW(MAX_PATH, buffer.as_mut_ptr()) };
    if length >= MAX_PATH || length == 0 {
        return None;
    }
    let mut text = String::from_utf16_lossy(&buffer[..length as usize]);
    // FilePath::StripTrailingSeparators: a drive's root ("C:\") keeps its separator.
    while text.len() > 3 && text.ends_with(['\\', '/']) {
        text.pop();
    }
    Some(PathBuf::from(text))
}

/// `base::GetHomeDir`.
fn home_dir() -> PathBuf {
    folder_path(CSIDL_PROFILE)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(temp_dir)
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

/// chrome::GetUserDownloadsDirectory: the Downloads known folder, else `Downloads` in Documents.
fn downloads_dir() -> PathBuf {
    let mut path: *mut u16 = std::ptr::null_mut();
    // SAFETY: on success the function gives a NUL-terminated string that CoTaskMemFree frees.
    unsafe {
        if SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut path) >= 0 && !path.is_null() {
            let mut length = 0;
            while *path.add(length) != 0 {
                length += 1;
            }
            let found = from_wide(std::slice::from_raw_parts(path, length));
            CoTaskMemFree(path.cast());
            return found;
        }
        if !path.is_null() {
            CoTaskMemFree(path.cast());
        }
    }
    folder_path(CSIDL_PERSONAL).unwrap_or_default().join("Downloads")
}

/// `GetModuleFileName(NULL, ...)`.
fn exe_path() -> PathBuf {
    let mut buffer = [0u16; MAX_PATH as usize];
    // SAFETY: the buffer's length is the one passed.
    let length = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buffer.as_mut_ptr(), MAX_PATH) };
    if length == 0 || length >= MAX_PATH {
        // Chromium gives up past MAX_PATH; an executable does not start from such a path in practice.
        return std::env::current_exe().unwrap_or_default();
    }
    from_wide(&buffer[..length as usize])
}

pub fn system_paths() -> SystemPaths {
    SystemPaths {
        home: home_dir(),
        app_data: folder_path(CSIDL_APPDATA).unwrap_or_default(),
        temp: temp_dir().unwrap_or_default(),
        desktop: folder_path(CSIDL_DESKTOPDIRECTORY).unwrap_or_default(),
        documents: folder_path(CSIDL_PERSONAL).unwrap_or_default(),
        downloads: downloads_dir(),
        videos: folder_path(CSIDL_MYVIDEO).unwrap_or_default(),
        exe: exe_path(),
    }
}
