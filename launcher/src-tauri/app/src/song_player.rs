//! What the Music tab plays (docs/design/music.md), played by the launcher's own process on Windows, as its
//! notification sounds are and for the same reason (notification_sounds.rs): one volume in the volume mixer for good.
//!
//! One song at a time, looped at the sample as the game loops it. The page keeps where the song is by its own clock
//! (src/renderer/pages/music/player.ts), and plays songs itself where this can't: on macOS and Linux.

use ppo_ipc::{Registry, Success};
use serde::{Deserialize, Serialize};

/// Calls overtake each other (a song is read before it plays), so the page numbers them: one older than the last that
/// was done does nothing.
type No = u64;

#[cfg_attr(not(windows), allow(dead_code))]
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

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Deserialize)]
struct Volume {
    volume: f32,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Deserialize)]
struct Stop {
    no: No,
}

pub fn register(registry: &mut Registry) {
    registry.handle("music_start", |song: Start| async move {
        #[cfg(windows)]
        let played = match player::start(song).await {
            Ok(()) => true,
            Err(err) => {
                log::warn!("A song could not be played by the launcher, the page plays it: {err:#}");
                false
            }
        };
        #[cfg(not(windows))]
        let played = {
            let _ = song;
            false
        };
        Ok(Played { played })
    });
    registry.handle("music_volume", |volume: Volume| async move {
        #[cfg(windows)]
        player::volume(volume.volume);
        #[cfg(not(windows))]
        let _ = volume;
        Ok(Success::OK)
    });
    registry.handle("music_stop", |stop: Stop| async move {
        #[cfg(windows)]
        player::stop(stop.no);
        #[cfg(not(windows))]
        let _ = stop;
        Ok(Success::OK)
    });
}

/// Where a song is, and what comes next of it.
#[cfg_attr(not(windows), allow(dead_code))]
struct Reader {
    channels: usize,
    /// In frames, as the loop.
    at: usize,
    looped: Option<(usize, usize)>,
    /// The volume the last samples had, and the one it goes to over the next.
    volume: (f32, f32),
}

#[cfg_attr(not(windows), allow(dead_code))]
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

#[cfg(windows)]
mod player {
    use super::{No, Reader, Start};
    use crate::notification_sounds::{open, read_asset, Wav};
    use anyhow::{anyhow, Result};
    use std::sync::{mpsc, Arc, Mutex, OnceLock};
    use std::time::Duration;
    use tokio::sync::oneshot;
    use windows::Win32::Media::Audio::{IAudioClient, IAudioRenderClient};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// How much of a song Windows holds at a time (in 100 ns), and how often more is given: little, so that its volume
    /// follows the slider.
    const BUFFER: i64 = 1_500_000;
    const TICK: Duration = Duration::from_millis(20);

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

    fn clamped(volume: f32) -> f32 {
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
        send(Command::Start(song, wav, started));
        answer.await.map_err(|_| anyhow!("the music thread ended"))?
    }

    pub fn volume(volume: f32) {
        send(Command::Volume(clamped(volume)));
    }

    pub fn stop(no: No) {
        send(Command::Stop(no));
    }

    struct Voice {
        client: IAudioClient,
        render: IAudioRenderClient,
        /// The frames the stream holds at most.
        capacity: u32,
        wav: Arc<Wav>,
        reader: Reader,
    }

    impl Voice {
        fn start(song: &Start, wav: Arc<Wav>) -> windows::core::Result<Voice> {
            let (client, render, capacity) = open(&wav, BUFFER)?;
            let reader = Reader::new(wav.channels, wav.rate, wav.samples.len(), song.at, song.looped, clamped(song.volume));
            let mut voice = Voice { client, render, capacity, wav, reader };
            voice.feed()?;
            // SAFETY: a stream of this thread's.
            unsafe { voice.client.Start()? };
            Ok(voice)
        }

        /// Gives the stream what it has room for; false once all of the song was heard.
        fn feed(&mut self) -> windows::core::Result<bool> {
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

    fn run(commands: &mpsc::Receiver<Command>) {
        // SAFETY: this thread's own apartment, for as long as the launcher runs.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut playing: Option<Voice> = None;
        let mut newest: No = 0;
        loop {
            let command = match &playing {
                None => match commands.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
                Some(_) => commands.recv_timeout(TICK).ok(),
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
                        Err(err) => Err(err.into()),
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
                        playing = Voice::start(&song, wav).inspect_err(|err| log::warn!("The song stopped: {err}")).ok();
                    }
                }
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
