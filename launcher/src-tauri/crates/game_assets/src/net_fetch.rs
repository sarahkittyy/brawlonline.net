//! What `net.fetch(pathToFileURL(file).toString())` answers in the launcher's Electron (34, Chromium
//! 132): the file's bytes, its type and its time, or nothing where the fetch rejects. Not a file of
//! the TypeScript: protocol.ts hands a file of the asset cache to it.
//!
//! The steps are Node's `pathToFileURL` and Chromium's loader of file addresses
//! (content/browser/loader/file_url_loader_factory.cc, started by Electron without directory
//! listings and without following shortcuts), with the type from net/base/mime_util.cc and
//! net/base/mime_sniffer.cc.

/// The file as the fetch answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedFile {
    /// The `Content-Type` header.
    pub content_type: String,
    /// The `Last-Modified` header: the file's time as an HTTP date.
    pub last_modified: String,
    pub body: Vec<u8>,
}

/// A file ending's type as the system has it (`net::GetPlatformMimeTypeFromExtension`), asked for
/// the endings Chromium's first list lacks. The ending comes without its dot.
pub type PlatformMimeType<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The longest path Windows opens for a program that does not ask for more (MAX_PATH with its end
/// mark). Electron does not ask, so a file past it is not found there.
const WINDOWS_MAX_PATH: usize = 259;

/// `net.fetch(pathToFileURL(file).toString())`, or `None` where it rejects (no such file, a
/// folder, a path the system refuses). `file` is an absolute path, as `path.resolve` gives it.
pub fn fetch_file(file: &str, platform: PlatformMimeType) -> Option<FetchedFile> {
    let path = file_url_path(file);
    if path.contains('\0') {
        return None;
    }
    if cfg!(windows) && path.encode_utf16().count() > WINDOWS_MAX_PATH {
        return None;
    }
    let info = file_info(&path)?;
    if info.is_directory {
        return None;
    }
    let body = std::fs::read(&path).ok()?;
    let content_type = match mime_type_from_file(&path, platform) {
        Some(mime) => mime,
        None => sniff_mime_type(&body[..body.len().min(MAX_BYTES_TO_SNIFF)]).to_string(),
    };
    Some(FetchedFile { content_type, last_modified: time_format_http(info.last_modified_secs), body })
}

/// The path Chromium gets back out of `pathToFileURL(file)`. Node's `new URL("file://" + path)`
/// drops what stands at the very end of an address and is a space or a control character (tabs
/// and line ends are written as escapes first, and stay); everything else comes back as it was.
fn file_url_path(file: &str) -> &str {
    file.trim_end_matches(|c: char| c <= ' ' && !matches!(c, '\t' | '\n' | '\r'))
}

struct FileInfo {
    is_directory: bool,
    /// Whole seconds since 1970.
    last_modified_secs: i64,
}

/// `base::GetFileInfo`: on Windows what the folder's entry says (no file is opened, so a device
/// name such as NUL is no file).
#[cfg(windows)]
fn file_info(path: &str) -> Option<FileInfo> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileAttributesExW, GetFileExInfoStandard, FILE_ATTRIBUTE_DIRECTORY, WIN32_FILE_ATTRIBUTE_DATA,
    };
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    // SAFETY: `wide` ends with a zero and `data` is a WIN32_FILE_ATTRIBUTE_DATA, as the call wants.
    let ok = unsafe { GetFileAttributesExW(wide.as_ptr(), GetFileExInfoStandard, (&mut data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast()) };
    if ok == 0 {
        return None;
    }
    // A file time counts 100 ns steps from 1601.
    let ticks = ((data.ftLastWriteTime.dwHighDateTime as i64) << 32) | data.ftLastWriteTime.dwLowDateTime as i64;
    Some(FileInfo {
        is_directory: data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        last_modified_secs: (ticks - 116_444_736_000_000_000).div_euclid(10_000_000),
    })
}

#[cfg(not(windows))]
fn file_info(path: &str) -> Option<FileInfo> {
    let meta = std::fs::metadata(path).ok()?;
    let secs = match meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_secs() as i64,
        Err(before) => -(before.duration().as_secs_f64().ceil() as i64),
    };
    Some(FileInfo { is_directory: meta.is_dir(), last_modified_secs: secs })
}

/// `base::TimeFormatHTTP`: "Mon, 14 Dec 2026 03:09:18 GMT".
pub fn time_format_http(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    // Days since 1970-01-01 to a date (Howard Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        day,
        MONTHS[(month - 1) as usize],
        year,
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

// --- net/base/mime_util.cc -----------------------------------------------------------------------

/// kPrimaryMappings: these win over what the system says. The first mapping in order of
/// appearance in the list wins.
const PRIMARY_MAPPINGS: &[(&str, &str)] = &[
    // Must precede audio/webm .
    ("video/webm", "webm"),
    // Must precede audio/mp3
    ("audio/mpeg", "mp3"),
    ("application/wasm", "wasm"),
    ("application/x-chrome-extension", "crx"),
    ("application/xhtml+xml", "xhtml,xht,xhtm"),
    ("audio/flac", "flac"),
    ("audio/mp3", "mp3"),
    ("audio/ogg", "ogg,oga,opus"),
    ("audio/wav", "wav"),
    ("audio/webm", "webm"),
    ("audio/x-m4a", "m4a"),
    ("image/avif", "avif"),
    ("image/gif", "gif"),
    ("image/jpeg", "jpeg,jpg"),
    ("image/png", "png"),
    ("image/apng", "png,apng"),
    ("image/svg+xml", "svg,svgz"),
    ("image/webp", "webp"),
    ("multipart/related", "mht,mhtml"),
    ("text/css", "css"),
    ("text/html", "html,htm,shtml,shtm"),
    ("text/javascript", "js,mjs"),
    ("text/xml", "xml"),
    ("video/mp4", "mp4,m4v"),
    ("video/ogg", "ogv,ogm"),
    // This is a primary mapping (overrides the platform) rather than secondary
    // to work around an issue when Excel is installed on Windows. Excel
    // registers csv as application/vnd.ms-excel instead of text/csv from RFC
    // 4180. See https://crbug.com/139105.
    ("text/csv", "csv"),
];

/// kSecondaryMappings: asked when the system has no type for the ending.
const SECONDARY_MAPPINGS: &[(&str, &str)] = &[
    // Must precede image/vnd.microsoft.icon .
    ("image/x-icon", "ico"),
    ("application/epub+zip", "epub"),
    ("application/font-woff", "woff"),
    ("application/gzip", "gz,tgz"),
    ("application/javascript", "js"),
    ("application/json", "json"), // Per http://www.ietf.org/rfc/rfc4627.txt.
    ("application/msword", "doc,dot"),
    ("application/octet-stream", "bin,exe,com"),
    ("application/pdf", "pdf"),
    ("application/pkcs7-mime", "p7m,p7c,p7z"),
    ("application/pkcs7-signature", "p7s"),
    ("application/postscript", "ps,eps,ai"),
    ("application/rdf+xml", "rdf"),
    ("application/rss+xml", "rss"),
    ("application/rtf", "rtf"),
    ("application/vnd.android.package-archive", "apk"),
    ("application/vnd.mozilla.xul+xml", "xul"),
    ("application/vnd.ms-excel", "xls"),
    ("application/vnd.ms-powerpoint", "ppt"),
    ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "pptx"),
    ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx"),
    ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx"),
    ("application/x-gzip", "gz,tgz"),
    ("application/x-mpegurl", "m3u8"),
    ("application/x-shockwave-flash", "swf,swl"),
    ("application/x-tar", "tar"),
    ("application/x-x509-ca-cert", "cer,crt"),
    ("application/zip", "zip"),
    // This is the platform mapping on recent versions of Windows 10.
    ("audio/webm", "weba"),
    ("image/bmp", "bmp"),
    ("image/jpeg", "jfif,pjpeg,pjp"),
    ("image/tiff", "tiff,tif"),
    ("image/vnd.microsoft.icon", "ico"),
    ("image/x-png", "png"),
    ("image/x-xbitmap", "xbm"),
    ("message/rfc822", "eml"),
    ("text/calendar", "ics"),
    ("text/html", "ehtml"),
    ("text/plain", "txt,text"),
    ("text/vtt", "vtt"),
    ("text/x-sh", "sh"),
    ("text/xml", "xsl,xbl,xslt"),
    ("video/mpeg", "mpeg,mpg"),
];

fn find_mime_type(mappings: &[(&'static str, &str)], ext: &str) -> Option<&'static str> {
    mappings
        .iter()
        .find(|(_, extensions)| extensions.split(',').any(|extension| extension.eq_ignore_ascii_case(ext)))
        .map(|(mime, _)| *mime)
}

/// `net::GetMimeTypeFromFile`: the type by the name's ending, `None` when no list has it (the
/// bytes then decide).
pub fn mime_type_from_file(path: &str, platform: PlatformMimeType) -> Option<String> {
    let extension = extension_of(path);
    if extension.is_empty() {
        return None;
    }
    let ext = &extension[1..];
    // We implement the same algorithm as Mozilla for mapping a file extension to
    // a mime type.  That is, we first check a hard-coded list (that cannot be
    // overridden), and then if not found there, we defer to the system registry.
    // Finally, we scan a secondary hard-coded list to catch types that we can
    // deduce but that we also want to allow the OS to override.
    if let Some(mime) = find_mime_type(PRIMARY_MAPPINGS, ext) {
        return Some(mime.to_string());
    }
    if let Some(mime) = platform(ext) {
        return Some(mime);
    }
    find_mime_type(SECONDARY_MAPPINGS, ext).map(str::to_string)
}

/// `base::FilePath::Extension()` of the path Chromium made absolute (`MakeAbsoluteFilePath`, which
/// on Windows also drops the dots and spaces a name ends with): the ending with its dot, or "".
fn extension_of(path: &str) -> &str {
    let is_separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    let mut base = path.rsplit(is_separator).next().unwrap_or(path);
    if cfg!(windows) {
        base = base.trim_end_matches(['.', ' ']);
    }
    match extension_separator_position(base) {
        Some(dot) => &base[dot..],
        None => "",
    }
}

/// base/files/file_path.cc `ExtensionSeparatorPosition`: the last dot, or the one before it for a
/// double ending such as ".tar.gz" and ".user.js".
fn extension_separator_position(base: &str) -> Option<usize> {
    const COMMON_DOUBLE_EXTENSION_SUFFIXES: [&str; 5] = ["bz", "bz2", "gz", "z", "xz"];
    const COMMON_DOUBLE_EXTENSIONS: [&str; 1] = ["user.js"];
    // Special case "." and ".."
    if base == "." || base == ".." {
        return None;
    }
    let last_dot = base.rfind('.')?;
    // No extension, or the extension is the whole filename.
    if last_dot == 0 {
        return Some(last_dot);
    }
    let Some(penultimate_dot) = base[..last_dot].rfind('.') else {
        return Some(last_dot);
    };
    let extension = &base[penultimate_dot + 1..];
    if COMMON_DOUBLE_EXTENSIONS.iter().any(|e| extension.eq_ignore_ascii_case(e)) {
        return Some(penultimate_dot);
    }
    let extension = &base[last_dot + 1..];
    if COMMON_DOUBLE_EXTENSION_SUFFIXES.iter().any(|e| extension.eq_ignore_ascii_case(e)) {
        // (Chromium counts in the units of a path's text: UTF-16 on Windows, bytes elsewhere.)
        let between = &base[penultimate_dot..last_dot];
        let length = if cfg!(windows) { between.encode_utf16().count() } else { between.len() };
        if length <= 5 && length > 1 {
            return Some(penultimate_dot);
        }
    }
    Some(last_dot)
}

/// `PlatformMimeUtil::GetPlatformMimeTypeFromExtension` of this system. On Windows:
/// HKEY_CLASSES_ROOT\.<ending>, the value "Content Type". (Linux's and macOS's are not ported: no
/// ending has a type of the system's there.)
pub fn platform_mime_type(ext: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};
        if ext.contains('\0') {
            return None;
        }
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let key = wide(&format!(".{ext}"));
        let value = wide("Content Type");
        let mut buffer = vec![0u16; 512];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: the key and value names end with a zero; `buffer` has `size` bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let units = (size as usize / 2).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..units]);
        let text = text.trim_end_matches('\0');
        (!text.is_empty()).then(|| text.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = ext;
        None
    }
}

// --- net/base/mime_sniffer.cc --------------------------------------------------------------------

/// kMaxBytesToSniff: the loader looks at this much of the file's start.
pub const MAX_BYTES_TO_SNIFF: usize = 1024;

/// The number of content bytes we need to use all our magic numbers.
const BYTES_REQUIRED_FOR_MAGIC: usize = 42;

/// kMagicNumbers: a '.' in the magic stands for any byte.
const MAGIC_NUMBERS: &[(&str, &[u8])] = &[
    // Source: HTML 5 specification
    ("application/pdf", b"%PDF-"),
    ("application/postscript", b"%!PS-Adobe-"),
    ("image/gif", b"GIF87a"),
    ("image/gif", b"GIF89a"),
    ("image/png", b"\x89PNG\x0D\x0A\x1A\x0A"),
    ("image/jpeg", b"\xFF\xD8\xFF"),
    ("image/bmp", b"BM"),
    // Source: Mozilla
    ("text/plain", b"#!"), // Script
    ("text/plain", b"%!"), // Script, similar to PS
    ("text/plain", b"From"),
    ("text/plain", b">From"),
    // Chrome specific
    ("application/x-gzip", b"\x1F\x8B\x08"),
    ("audio/x-pn-realaudio", b"\x2E\x52\x4D\x46"),
    ("video/x-ms-asf", b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C"),
    ("image/tiff", b"I I"),
    ("image/tiff", b"II*"),
    ("image/tiff", b"MM\x00*"),
    ("audio/mpeg", b"ID3"),
    ("image/webp", b"RIFF....WEBPVP"),
    ("video/webm", b"\x1A\x45\xDF\xA3"),
    ("application/zip", b"PK\x03\x04"),
    ("application/x-rar-compressed", b"Rar!\x1A\x07\x00"),
    ("application/x-msmetafile", b"\xD7\xCD\xC6\x9A"),
    ("application/octet-stream", b"MZ"), // EXE
];

/// Byte order marks: with one, the content is not looked at for binary bytes.
const BYTE_ORDER_MARKS: [&[u8]; 3] = [b"\xFE\xFF", b"\xFF\xFE", b"\xEF\xBB\xBF"];

/// Compare content header to a magic number where magic_entry can contain '.'
/// for single character of anything, allowing some bytes to be skipped.
fn magic_cmp(content: &[u8], magic: &[u8]) -> bool {
    content.len() >= magic.len() && magic.iter().zip(content).all(|(m, c)| *m == b'.' || m == c)
}

/// `LooksLikeBinary`: the bytes which are considered to be "binary" are all < 0x20, but for tab,
/// line feed, carriage return, form feed and escape (https://mimesniff.spec.whatwg.org/#binary-data-byte).
fn looks_like_binary(content: &[u8]) -> bool {
    const BINARY_BITS: u32 = !(1 << b'\t' | 1 << b'\n' | 1 << b'\r' | 1 << 0x0C | 1 << 0x1B);
    content.iter().any(|&byte| byte < 0x20 && BINARY_BITS & (1 << byte) != 0)
}

/// `net::SniffMimeType(content, <a file address>, "", ForceSniffFileUrlsForHtml::kDisabled)`, as
/// the loader of file addresses calls it for a name no list knows: text or bytes by a look at the
/// content (no HTML sniffing for a file), then the magic numbers. `content` is the file's start,
/// [`MAX_BYTES_TO_SNIFF`] at most.
pub fn sniff_mime_type(content: &[u8]) -> &'static str {
    let content = &content[..content.len().min(MAX_BYTES_TO_SNIFF)];
    // SniffBinary
    let mut result = if BYTE_ORDER_MARKS.iter().any(|mark| magic_cmp(content, mark)) {
        // If there is BOM, we think the buffer is not binary.
        "text/plain"
    } else if looks_like_binary(content) {
        "application/octet-stream"
    } else {
        "text/plain"
    };
    // (SniffCRX and SniffForOfficeDocs want the endings .crx, .doc, .xls, .ppt, .docx, .xlsx and
    // .pptx, which the lists know: a file with one of them is never sniffed.)
    // SniffForMagicNumbers
    let head = &content[..content.len().min(BYTES_REQUIRED_FOR_MAGIC)];
    if let Some((mime, _)) = MAGIC_NUMBERS.iter().find(|(_, magic)| magic_cmp(head, magic)) {
        result = mime;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_time_is_an_http_date() {
        assert_eq!(time_format_http(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(time_format_http(1_797_217_758), "Mon, 14 Dec 2026 03:09:18 GMT");
        assert_eq!(time_format_http(951_782_400), "Tue, 29 Feb 2000 00:00:00 GMT");
        assert_eq!(time_format_http(-1), "Wed, 31 Dec 1969 23:59:59 GMT");
    }

    #[test]
    fn an_ending_is_chromiums() {
        let of = |name: &str| extension_of(name).to_string();
        assert_eq!(of("a/b.d/x.PNG"), ".PNG");
        assert_eq!(of("a/b.d/x"), "");
        assert_eq!(of("x.tar.gz"), ".tar.gz");
        assert_eq!(of("x.json.gz"), ".json.gz");
        assert_eq!(of("x.longer.gz"), ".gz");
        assert_eq!(of("x.user.js"), ".user.js");
        assert_eq!(of(".json"), ".json");
        assert_eq!(of("dots...png"), ".png");
        assert_eq!(of(".."), "");
    }

    #[test]
    fn a_type_comes_from_the_lists_the_system_or_the_bytes() {
        let none: PlatformMimeType = &|_| None;
        let system: PlatformMimeType = &|ext| (ext == "json" || ext == "csv" || ext == "ttf").then(|| "system/type".to_string());
        assert_eq!(mime_type_from_file("a.PNG", none).as_deref(), Some("image/png"));
        assert_eq!(mime_type_from_file("a.json", none).as_deref(), Some("application/json"));
        assert_eq!(mime_type_from_file("a.json", system).as_deref(), Some("system/type"));
        assert_eq!(mime_type_from_file("a.csv", system).as_deref(), Some("text/csv"));
        assert_eq!(mime_type_from_file("a.ttf", none), None);
        assert_eq!(mime_type_from_file("a.ttf", system).as_deref(), Some("system/type"));
        assert_eq!(mime_type_from_file("a", system), None);
        assert_eq!(sniff_mime_type(b"\x00\x01\x00\x00"), "application/octet-stream");
        assert_eq!(sniff_mime_type(b"plain words"), "text/plain");
        assert_eq!(sniff_mime_type(b""), "text/plain");
        assert_eq!(sniff_mime_type(b"\x89PNG\x0D\x0A\x1A\x0A..."), "image/png");
        assert_eq!(sniff_mime_type(b"RIFFxxxxWEBPVP8 "), "image/webp");
        assert_eq!(sniff_mime_type(b"<!doctype html>"), "text/plain");
    }

    #[cfg(windows)]
    #[test]
    fn windows_is_asked_for_an_endings_type() {
        // (Every Windows has this one; the rest is the PC's.)
        assert_eq!(platform_mime_type("txt").as_deref(), Some("text/plain"));
        assert_eq!(platform_mime_type("TXT").as_deref(), Some("text/plain"));
        assert_eq!(platform_mime_type("no such ending of a file"), None);
        assert_eq!(platform_mime_type(""), None);
    }
}
