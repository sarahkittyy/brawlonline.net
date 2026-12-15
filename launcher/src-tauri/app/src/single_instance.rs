//! One launcher per profile folder: Electron's `app.requestSingleInstanceLock()` and its
//! `second-instance` event, as main.ts uses them.
//!
//! The lock belongs to the userData folder, as Electron's does (Chromium keeps it per profile
//! folder): a development launcher, a staging build and an installed one have a folder each and so
//! do not see each other. The first launcher listens on a local socket named after the folder; a
//! later start connects to it, hands over its command line and working folder, and ends.

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Stream};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

/// What a later start hands to the first (Electron's `second-instance` arguments).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondInstance {
    pub argv: Vec<String>,
    #[serde(rename = "workingDirectory")]
    pub working_directory: String,
}

/// The first line of a connection, from the launcher that holds the lock.
#[derive(Debug, Serialize, Deserialize)]
struct Hello {
    pid: u32,
}

/// How long a later start waits for the first one to take its command line.
const HAND_OVER_WAIT: Duration = Duration::from_secs(20);

/// What a launcher that is quitting answers instead of its hello (Chromium's `SHUTDOWN` token on
/// Linux): the later start takes the profile itself. The AppImage update's restart needs it: the
/// updated AppImage is started while the old launcher quits, and found it still listening.
const SHUTTING_DOWN: &str = "SHUTDOWN";

#[cfg(target_os = "linux")]
static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The launcher has begun to quit: later starts no longer hand their command line to it (Linux;
/// Chromium's ProcessSingleton answers so once the browser shuts down).
#[cfg(target_os = "linux")]
pub fn quitting() {
    QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// How a hand-over went.
#[derive(Debug, PartialEq, Eq)]
enum HandOver {
    Taken,
    NotTaken,
    /// The launcher at the other end is quitting.
    ShuttingDown,
}

/// FNV-1a, 64 bits: a name for the folder that fits a socket's.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The socket of the launcher whose profile is `user_data`.
pub fn socket_name(user_data: &Path, windows: bool) -> String {
    let folder = user_data.to_string_lossy();
    if windows {
        // File names are the same in any letter case there, and either slash.
        let folder = folder.to_lowercase().replace('/', "\\");
        format!(r"\\.\pipe\brawl-online-launcher-{:016x}", hash(folder.trim_end_matches('\\')))
    } else {
        let folder = folder.trim_end_matches('/');
        std::env::temp_dir().join(format!("brawl-online-launcher-{:016x}.sock", hash(folder))).to_string_lossy().into_owned()
    }
}

/// The lock, held for the life of the process.
pub struct Lock {
    _thread: std::thread::JoinHandle<()>,
}

pub enum Outcome {
    /// This is the profile's only launcher. `on_second_instance` is called for every later start.
    Obtained(Lock),
    /// Another launcher has the profile and has been handed this one's command line: main.ts quits.
    HandedOver,
}

fn connect(name: &str) -> std::io::Result<Stream> {
    Stream::connect(name.to_fs_name::<GenericFilePath>()?)
}

/// Hands this start's command line to the launcher at the other end.
fn hand_over(stream: Stream, second: &SecondInstance) -> HandOver {
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let message = serde_json::to_string(second).unwrap_or_default();
    std::thread::spawn(move || {
        let result = (|| -> std::io::Result<HandOver> {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line)?;
            if line.trim() == SHUTTING_DOWN {
                return Ok(HandOver::ShuttingDown);
            }
            // The window it shows may come to the front although this process was the one started
            // (Chromium does the same before it notifies the running browser).
            #[cfg(windows)]
            if let Ok(hello) = serde_json::from_str::<Hello>(&line) {
                // SAFETY: a plain call with a process id.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(hello.pid) };
            }
            let stream = reader.get_mut();
            stream.write_all(message.as_bytes())?;
            stream.write_all(b"\n")?;
            stream.flush()?;
            line.clear();
            reader.read_line(&mut line)?;
            Ok(if line.trim() == "ok" { HandOver::Taken } else { HandOver::NotTaken })
        })();
        let _ = done_tx.send(result.unwrap_or(HandOver::NotTaken));
    });
    done_rx.recv_timeout(HAND_OVER_WAIT).unwrap_or(HandOver::NotTaken)
}

fn serve(stream: Stream, on_second_instance: &(dyn Fn(SecondInstance) + Send + Sync)) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    #[cfg(target_os = "linux")]
    if QUITTING.load(std::sync::atomic::Ordering::SeqCst) {
        reader.get_mut().write_all(format!("{SHUTTING_DOWN}\n").as_bytes())?;
        return reader.get_mut().flush();
    }
    let hello = serde_json::to_string(&Hello { pid: std::process::id() }).unwrap_or_default();
    reader.get_mut().write_all(format!("{hello}\n").as_bytes())?;
    reader.get_mut().flush()?;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let second = serde_json::from_str::<SecondInstance>(&line).map_err(std::io::Error::other)?;
    // The later start goes on once this launcher has handled its command line.
    on_second_instance(second);
    reader.get_mut().write_all(b"ok\n")?;
    reader.get_mut().flush()?;
    Ok(())
}

/// `app.requestSingleInstanceLock()` for the profile at `user_data`.
pub fn request(
    user_data: &Path,
    second: &SecondInstance,
    on_second_instance: impl Fn(SecondInstance) + Send + Sync + 'static,
) -> std::io::Result<Outcome> {
    let name = socket_name(user_data, cfg!(windows));
    let mut last_error = None;
    // Two launchers started together: one of them gets the socket, the other finds it at its
    // second look.
    for _ in 0..3 {
        if let Ok(stream) = connect(&name) {
            if hand_over(stream, second) == HandOver::Taken {
                return Ok(Outcome::HandedOver);
            }
        }
        // Nobody answers, or the launcher there is quitting: a socket file left by a launcher that is
        // gone, or one that ends, is in the way (not on Windows). The quitting one keeps listening on
        // the file it had, which no later start finds any more.
        #[cfg(unix)]
        let _ = ppo_common::node_fs::unlink_sync(std::path::Path::new(&name));
        match ListenerOptions::new().name(name.as_str().to_fs_name::<GenericFilePath>()?).create_sync() {
            Ok(listener) => {
                let thread = std::thread::Builder::new().name("single-instance".into()).spawn(move || {
                    for stream in listener.incoming().flatten() {
                        if let Err(err) = serve(stream, &on_second_instance) {
                            log::warn!("A second start of the launcher did not hand over its command line: {err}");
                        }
                    }
                })?;
                return Ok(Outcome::Obtained(Lock { _thread: thread }));
            }
            Err(err) => last_error = Some(err),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("the launcher's lock could not be taken")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ppo-single-instance-{name}-{}", std::process::id()))
    }

    #[test]
    fn the_lock_is_the_profile_folders() {
        let a = socket_name(Path::new(r"C:\Users\p\AppData\Roaming\Brawl Online"), true);
        assert!(a.starts_with(r"\\.\pipe\brawl-online-launcher-"));
        // The same folder, written another way.
        assert_eq!(a, socket_name(Path::new(r"c:/users/p/appdata/roaming/brawl online\"), true));
        // A development launcher's folder is another launcher's.
        assert_ne!(a, socket_name(Path::new(r"C:\Users\p\AppData\Roaming\Brawl Online-dev"), true));
        let unix = socket_name(Path::new("/home/p/.config/Brawl Online"), false);
        assert!(unix.ends_with(".sock"));
        assert_ne!(unix, socket_name(Path::new("/home/p/.config/brawl online"), false));
        assert_eq!(unix, socket_name(Path::new("/home/p/.config/Brawl Online/"), false));
    }

    #[test]
    fn a_second_start_hands_its_command_line_to_the_first_and_another_profile_is_its_own() {
        let profile = scratch("first");
        let (tx, rx) = mpsc::channel();
        let own = SecondInstance { argv: vec!["launcher".into()], working_directory: "/".into() };
        let first = request(&profile, &own, move |second| tx.send(second).unwrap()).unwrap();
        assert!(matches!(first, Outcome::Obtained(_)));

        let second = SecondInstance {
            argv: vec!["launcher".into(), "brawlonline://room/join?code=BCDF".into(), "replay é.brep".into()],
            working_directory: r"C:\somewhere else".into(),
        };
        let outcome = request(&profile, &second, |_| panic!("the second start is not the first")).unwrap();
        assert!(matches!(outcome, Outcome::HandedOver));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), second);
        // And again: the first keeps listening.
        assert!(matches!(request(&profile, &own, |_| ()).unwrap(), Outcome::HandedOver));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), own);

        // Linux: once the first is quitting, a later start takes the profile (the AppImage update's
        // restart), and the start after that hands over to it.
        #[cfg(target_os = "linux")]
        {
            quitting();
            let (tx2, rx2) = mpsc::channel();
            let next = request(&profile, &own, move |second| tx2.send(second).unwrap()).unwrap();
            assert!(matches!(next, Outcome::Obtained(_)));
            QUITTING.store(false, std::sync::atomic::Ordering::SeqCst);
            assert!(matches!(request(&profile, &second, |_| ()).unwrap(), Outcome::HandedOver));
            assert_eq!(rx2.recv_timeout(Duration::from_secs(5)).unwrap(), second);
            assert!(rx.try_recv().is_err());
        }

        // Another profile folder has its own lock.
        let other = request(&scratch("other"), &own, |_| ()).unwrap();
        assert!(matches!(other, Outcome::Obtained(_)));
        assert!(rx.try_recv().is_err());
    }
}
