//! What the Music tab plays (docs/design/music.md), played by the launcher's own process on Windows and Linux. On
//! Windows for the reason its notification sounds are (notification_sounds.rs): one volume in the volume mixer for
//! good. On Linux because WebKitGTK decodes and plays with the system's GStreamer, which without gst-plugins-good has
//! neither WAV nor a sound output (Arch installs WebKitGTK without it): no song was heard there (bug report #995).
//!
//! One song at a time, looped at the sample as the game loops it. The page keeps where the song is by its own clock
//! (src/renderer/pages/music/player.ts), and plays songs itself where this can't: on macOS, and on a Linux without PulseAudio's library.

use ppo_ipc::{Registry, Success};
use serde::{Deserialize, Serialize};

/// Calls overtake each other (a song is read before it plays), so the page numbers them: one older than the last that
/// was done does nothing.
type No = u64;

/// (`log::warn!` goes to stderr only: this is main.log.)
#[cfg(any(windows, target_os = "linux"))]
const LOG: ppo_core::Scope = ppo_core::Scope::new("music");

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
#[derive(Deserialize)]
struct Start {
    no: No,
    /// The song's address in the asset cache (`game-asset://cache/music/play/….wav`).
    url: String,
    /// Where it starts, in seconds.
    at: f64,
    #[serde(rename = "loop")]
    looped: Option<[f64; 2]>,
    volume: f32,
}

#[derive(Serialize)]
struct Played {
    /// False: the page plays it.
    played: bool,
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
#[derive(Deserialize)]
struct Volume {
    volume: f32,
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
#[derive(Deserialize)]
struct Stop {
    no: No,
}

pub fn register(registry: &mut Registry) {
    registry.handle("music_start", |song: Start| async move {
        #[cfg(any(windows, target_os = "linux"))]
        let played = match player::start(song).await {
            Ok(()) => true,
            Err(err) => {
                // (Once a run: it is so for every song.)
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| LOG.warn(format!("A song could not be played by the launcher, the page plays it: {err:#}")));
                false
            }
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let played = {
            let _ = song;
            false
        };
        Ok(Played { played })
    });
    registry.handle("music_volume", |volume: Volume| async move {
        #[cfg(any(windows, target_os = "linux"))]
        player::volume(volume.volume);
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = volume;
        Ok(Success::OK)
    });
    registry.handle("music_stop", |stop: Stop| async move {
        #[cfg(any(windows, target_os = "linux"))]
        player::stop(stop.no);
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = stop;
        Ok(Success::OK)
    });
}

/// Where a song is, and what comes next of it.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
struct Reader {
    channels: usize,
    /// In frames, as the loop.
    at: usize,
    looped: Option<(usize, usize)>,
    /// The volume the last samples had, and the one it goes to over the next.
    volume: (f32, f32),
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
impl Reader {
    fn new(channels: u16, rate: u32, samples: usize, at: f64, looped: Option<[f64; 2]>, volume: f32) -> Reader {
        let channels = usize::from(channels);
        let len = samples / channels;
        let frame = |seconds: f64| ((seconds * f64::from(rate)).round().max(0.0) as usize).min(len);
        let looped = looped.map(|[start, end]| (frame(start), frame(end))).filter(|(start, end)| start < end);
        Reader { channels, at: frame(at), looped, volume: (volume, volume) }
    }

    /// Fills `out` with the next of `samples`; how many frames it had.
    fn read(&mut self, samples: &[i16], out: &mut [i16]) -> usize {
        let frames = out.len() / self.channels;
        let (from, to) = self.volume;
        let mut done = 0;
        while done < frames {
            let end = match self.looped {
                Some((start, end)) => {
                    // (Started past the loop's end, it goes back into it as the game would.)
                    if self.at >= end {
                        self.at = start;
                    }
                    end
                }
                None => samples.len() / self.channels,
            };
            let some = (end - self.at).min(frames - done);
            if some == 0 {
                break;
            }
            let part = &samples[self.at * self.channels..(self.at + some) * self.channels];
            for (i, (o, s)) in out[done * self.channels..].iter_mut().zip(part).enumerate() {
                let along = (done + i / self.channels + 1) as f32 / frames as f32;
                *o = (f32::from(*s) * (from + (to - from) * along)).round() as i16;
            }
            self.at += some;
            done += some;
        }
        self.volume.0 = to;
        done
    }
}

#[cfg(any(windows, target_os = "linux"))]
mod player {
    use super::voice::{self, Voice};
    use super::{No, Start, LOG};
    use crate::notification_sounds::{read_asset, Wav};
    use anyhow::{anyhow, Result};
    use std::sync::{mpsc, Arc, Mutex, OnceLock};
    use std::time::Duration;
    use tokio::sync::oneshot;

    /// How long the system's sound may take to start a song before the page plays it.
    const START: Duration = Duration::from_secs(5);

    enum Command {
        Start(Start, Arc<Wav>, oneshot::Sender<Result<()>>),
        Volume(f32),
        Stop(No),
    }

    fn send(command: Command) {
        static THREAD: OnceLock<Mutex<mpsc::Sender<Command>>> = OnceLock::new();
        let thread = THREAD.get_or_init(|| {
            let (sender, commands) = mpsc::channel();
            // (Without the thread every start fails, and the page plays.)
            let _ = std::thread::Builder::new().name("music".into()).spawn(move || run(&commands));
            Mutex::new(sender)
        });
        let _ = thread.lock().unwrap_or_else(|e| e.into_inner()).send(command);
    }

    pub fn clamped(volume: f32) -> f32 {
        if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// Answers once the song has started, or with why it has not.
    pub async fn start(song: Start) -> Result<()> {
        // The last song read: it starts again wherever its bar is clicked.
        static LAST: Mutex<Option<(String, Arc<Wav>)>> = Mutex::new(None);
        let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
        let known = last().as_ref().filter(|(url, _)| *url == song.url).map(|(_, wav)| wav.clone());
        let wav = match known {
            Some(wav) => wav,
            None => {
                let url = song.url.clone();
                let wav = Arc::new(tokio::task::spawn_blocking(move || read_asset(&url)).await??);
                *last() = Some((song.url.clone(), wav.clone()));
                wav
            }
        };
        let (started, answer) = oneshot::channel();
        let no = song.no;
        send(Command::Start(song, wav, started));
        match tokio::time::timeout(START, answer).await {
            Ok(answer) => answer.map_err(|_| anyhow!("the music thread ended"))?,
            Err(_) => {
                // (It would play over the page's, should it start after all.)
                stop(no);
                Err(anyhow!("the system's sound did not answer"))
            }
        }
    }

    pub fn volume(volume: f32) {
        send(Command::Volume(clamped(volume)));
    }

    pub fn stop(no: No) {
        send(Command::Stop(no));
    }

    fn run(commands: &mpsc::Receiver<Command>) {
        voice::prepare_thread();
        let mut playing: Option<Voice> = None;
        let mut newest: No = 0;
        loop {
            let command = match &playing {
                None => match commands.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
                Some(_) => commands.recv_timeout(voice::WAIT).ok(),
            };
            match command {
                Some(Command::Start(song, _, started)) if song.no < newest => {
                    let _ = started.send(Ok(()));
                }
                Some(Command::Start(song, wav, started)) => {
                    newest = song.no;
                    playing = None;
                    let _ = started.send(match Voice::start(&song, wav) {
                        Ok(voice) => {
                            playing = Some(voice);
                            Ok(())
                        }
                        Err(err) => Err(err),
                    });
                }
                Some(Command::Volume(volume)) => {
                    if let Some(voice) = &mut playing {
                        voice.reader.volume.1 = volume;
                    }
                }
                Some(Command::Stop(no)) if no >= newest => {
                    newest = no;
                    playing = None;
                }
                Some(Command::Stop(_)) | None => {}
            }
            if let Some(voice) = &mut playing {
                match voice.feed() {
                    Ok(true) => {}
                    Ok(false) => playing = None,
                    // Its device is gone: on with the one there is now.
                    Err(_) => {
                        let (wav, reader) = (voice.wav.clone(), &voice.reader);
                        let rate = f64::from(wav.rate);
                        let song = Start {
                            no: newest,
                            url: String::new(),
                            at: reader.at as f64 / rate,
                            looped: reader.looped.map(|(start, end)| [start as f64 / rate, end as f64 / rate]),
                            volume: reader.volume.1,
                        };
                        playing = Voice::start(&song, wav).inspect_err(|err| LOG.warn(format!("The song stopped: {err:#}"))).ok();
                    }
                }
            }
        }
    }
}

/// A song in Windows' sound (WASAPI).
#[cfg(windows)]
mod voice {
    use super::player::clamped;
    use super::{Reader, Start};
    use crate::notification_sounds::{open, Wav};
    use anyhow::Result;
    use std::sync::Arc;
    use std::time::Duration;
    use windows::Win32::Media::Audio::{IAudioClient, IAudioRenderClient};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// How much of a song Windows holds at a time (in 100 ns), and how often more is given: little, so that its volume
    /// follows the slider.
    const BUFFER: i64 = 1_500_000;
    pub const WAIT: Duration = Duration::from_millis(20);

    pub fn prepare_thread() {
        // SAFETY: this thread's own apartment, for as long as the launcher runs.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }

    pub struct Voice {
        client: IAudioClient,
        render: IAudioRenderClient,
        /// The frames the stream holds at most.
        capacity: u32,
        pub wav: Arc<Wav>,
        pub reader: Reader,
    }

    impl Voice {
        pub fn start(song: &Start, wav: Arc<Wav>) -> Result<Voice> {
            let (client, render, capacity) = open(&wav, BUFFER)?;
            let reader = Reader::new(wav.channels, wav.rate, wav.samples.len(), song.at, song.looped, clamped(song.volume));
            let mut voice = Voice { client, render, capacity, wav, reader };
            voice.feed()?;
            // SAFETY: a stream of this thread's.
            unsafe { voice.client.Start()? };
            Ok(voice)
        }

        /// Gives the stream what it has room for; false once all of the song was heard.
        pub fn feed(&mut self) -> Result<bool> {
            // SAFETY: GetBuffer's memory holds the frames asked for (never more than are free), until ReleaseBuffer.
            unsafe {
                let waiting = self.client.GetCurrentPadding()?;
                let free = self.capacity.saturating_sub(waiting);
                if free == 0 {
                    return Ok(true);
                }
                let to = self.render.GetBuffer(free)?;
                let out = std::slice::from_raw_parts_mut(to.cast::<i16>(), free as usize * self.reader.channels);
                let had = self.reader.read(&self.wav.samples, out);
                self.render.ReleaseBuffer(had as u32, 0)?;
                Ok(had > 0 || waiting > 0)
            }
        }
    }

    impl Drop for Voice {
        fn drop(&mut self) {
            // SAFETY: a stream of this thread's.
            let _ = unsafe { self.client.Stop() };
        }
    }
}

/// A song in PulseAudio's sound, which PipeWire answers too: libpulse-simple, loaded when the first song plays, so that
/// the launcher starts without it.
#[cfg(target_os = "linux")]
mod voice {
    use super::player::clamped;
    use super::{Reader, Start};
    use crate::notification_sounds::Wav;
    use anyhow::{bail, Context, Result};
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    /// A part of a song given at a time, and how much of it the sound server holds: little, so that its volume follows
    /// the slider.
    const PART_MS: u32 = 20;
    const BUFFER_MS: u32 = 150;
    /// (Giving a part waits until there is room for it.)
    pub const WAIT: Duration = Duration::ZERO;

    const PA_STREAM_PLAYBACK: c_int = 1;
    const PA_SAMPLE_S16LE: c_int = 3;
    /// The server's own choice, in `BufferAttr`.
    const DEFAULT: u32 = u32::MAX;

    #[repr(C)]
    struct SampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct BufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    type New = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        c_int,
        *const c_char,
        *const c_char,
        *const SampleSpec,
        *const c_void,
        *const BufferAttr,
        *mut c_int,
    ) -> *mut c_void;
    type Write = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
    type Do = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;
    type Free = unsafe extern "C" fn(*mut c_void);

    struct Pulse {
        new: New,
        write: Write,
        drain: Do,
        flush: Do,
        free: Free,
    }

    fn pulse() -> Result<&'static Pulse> {
        static PULSE: OnceLock<Option<Pulse>> = OnceLock::new();
        // The AppImage's own copy of WebKitGTK (packaging/linux/README.md) has GStreamer's plugins and a libpulse of its
        // own, which is not the system's libpulse-simple's: the page plays there.
        if std::env::var_os("PPO_WEBKIT_BUNDLE").is_some() {
            bail!("the web view is the AppImage's own");
        }
        PULSE
            .get_or_init(|| {
                // SAFETY: the library stays loaded, and the functions have the types of pulse/simple.h.
                unsafe {
                    let library = libc::dlopen(c"libpulse-simple.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                    if library.is_null() {
                        return None;
                    }
                    let function = |name: &CStr| Some(libc::dlsym(library, name.as_ptr())).filter(|f| !f.is_null());
                    Some(Pulse {
                        new: std::mem::transmute::<*mut c_void, New>(function(c"pa_simple_new")?),
                        write: std::mem::transmute::<*mut c_void, Write>(function(c"pa_simple_write")?),
                        drain: std::mem::transmute::<*mut c_void, Do>(function(c"pa_simple_drain")?),
                        flush: std::mem::transmute::<*mut c_void, Do>(function(c"pa_simple_flush")?),
                        free: std::mem::transmute::<*mut c_void, Free>(function(c"pa_simple_free")?),
                    })
                }
            })
            .as_ref()
            .context("libpulse-simple.so.0 could not be loaded")
    }

    pub fn prepare_thread() {}

    pub struct Voice {
        pulse: &'static Pulse,
        stream: *mut c_void,
        /// The samples of a part.
        part: Vec<i16>,
        pub wav: Arc<Wav>,
        pub reader: Reader,
    }

    impl Voice {
        pub fn start(song: &Start, wav: Arc<Wav>) -> Result<Voice> {
            let pulse = pulse()?;
            let channels = wav.channels as u8;
            let bytes = |ms: u32| wav.rate * ms / 1000 * u32::from(channels) * 2;
            let spec = SampleSpec { format: PA_SAMPLE_S16LE, rate: wav.rate, channels };
            let buffer = BufferAttr { maxlength: DEFAULT, tlength: bytes(BUFFER_MS), prebuf: DEFAULT, minreq: DEFAULT, fragsize: DEFAULT };
            let mut error = 0;
            // SAFETY: the names and structures outlive the call that reads them.
            let stream = unsafe {
                (pulse.new)(
                    null(),
                    c"Brawl Online".as_ptr(),
                    PA_STREAM_PLAYBACK,
                    null(),
                    c"Music".as_ptr(),
                    &spec,
                    null(),
                    &buffer,
                    &mut error,
                )
            };
            if stream.is_null() {
                bail!("PulseAudio's error {error}");
            }
            let reader = Reader::new(wav.channels, wav.rate, wav.samples.len(), song.at, song.looped, clamped(song.volume));
            let part = vec![0; bytes(PART_MS) as usize / 2];
            let mut voice = Voice { pulse, stream, part, wav, reader };
            voice.feed()?;
            Ok(voice)
        }

        /// Gives the stream the next part, once it has room for it; false once all of the song was heard.
        pub fn feed(&mut self) -> Result<bool> {
            let had = self.reader.read(&self.wav.samples, &mut self.part) * self.reader.channels;
            let mut error = 0;
            // SAFETY: this voice's stream, and `had` samples of `part`.
            let done = unsafe {
                if had == 0 {
                    (self.pulse.drain)(self.stream, &mut error)
                } else {
                    (self.pulse.write)(self.stream, self.part.as_ptr().cast(), had * 2, &mut error)
                }
            };
            if done < 0 {
                bail!("PulseAudio's error {error}");
            }
            Ok(had > 0)
        }
    }

    impl Drop for Voice {
        fn drop(&mut self) {
            // SAFETY: this voice's stream, used no more. (What it still holds is not heard.)
            unsafe {
                (self.pulse.flush)(self.stream, null_mut());
                (self.pulse.free)(self.stream);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 frames of two channels: 0 0, 100 -100, 200 -200…
    fn song() -> Vec<i16> {
        (0..10).flat_map(|i| [i * 100, -i * 100]).collect()
    }

    fn left(out: &[i16]) -> Vec<i16> {
        out.chunks(2).map(|f| f[0]).collect()
    }

    #[test]
    fn loops_at_the_sample() {
        let samples = song();
        let mut r = Reader::new(2, 10, samples.len(), 0.5, Some([0.2, 0.8]), 1.0);
        let mut out = [0; 16];
        assert_eq!(r.read(&samples, &mut out), 8);
        assert_eq!(left(&out), [500, 600, 700, 200, 300, 400, 500, 600]);
        assert_eq!(out[1], -500);
        // Started after the loop.
        let mut r = Reader::new(2, 10, samples.len(), 0.9, Some([0.2, 0.8]), 1.0);
        r.read(&samples, &mut out);
        assert_eq!(left(&out)[..2], [200, 300]);
    }

    #[test]
    fn ends_without_a_loop() {
        let samples = song();
        let mut r = Reader::new(2, 10, samples.len(), 0.7, None, 1.0);
        let mut out = [0; 16];
        assert_eq!(r.read(&samples, &mut out), 3);
        assert_eq!(left(&out)[..3], [700, 800, 900]);
        assert_eq!(r.read(&samples, &mut out), 0);
        // (A loop of nothing is none.)
        assert_eq!(Reader::new(2, 10, samples.len(), 0.0, Some([0.8, 0.8]), 1.0).looped, None);
    }

    #[test]
    fn the_volume_moves_without_a_step() {
        let samples = vec![1000; 20];
        let mut r = Reader::new(2, 10, samples.len(), 0.0, Some([0.0, 1.0]), 1.0);
        r.volume.1 = 0.0;
        let mut out = [0; 8];
        r.read(&samples, &mut out);
        assert_eq!(left(&out), [750, 500, 250, 0]);
        r.read(&samples, &mut out);
        assert_eq!(left(&out), [0; 4]);
    }
}
