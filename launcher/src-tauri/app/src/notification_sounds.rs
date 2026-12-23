//! The launcher's notification sounds, played by the launcher's own process on Windows.
//!
//! Played in the page they are the web view's: Windows' volume mixer (and EarTrumpet) shows them with WebView2's icon,
//! and keeps their volume under WebView2's program, `...\EdgeWebView\Application\<version>\msedgewebview2.exe`. Every
//! update of WebView2 is another path there, so the volume a player set was gone every week or so. Played here they
//! are "Brawl Online.exe"'s: its icon, and one volume for good.
//!
//! macOS and Linux play them in the page (src/renderer/lib/social/sounds.ts), and so does Windows when this can't.

use ppo_ipc::Registry;
use serde::{Deserialize, Serialize};

/// The page's call (src/main/ipc.ts `playSound`).
const PLAY: &str = "playSound";

#[derive(Deserialize)]
struct Play {
    /// The sound's address in the asset cache (`game-asset://cache/sounds/invite.wav`).
    url: String,
    /// 0-1, Settings' notification volume.
    volume: f32,
}

#[derive(Serialize)]
struct Played {
    /// False: the page plays it.
    played: bool,
}

pub fn register(registry: &mut Registry) {
    registry.handle(PLAY, |sound: Play| async move {
        #[cfg(windows)]
        let played = match player::play(sound).await {
            Ok(()) => true,
            Err(err) => {
                log::warn!("A sound could not be played by the launcher, the page plays it: {err:#}");
                false
            }
        };
        #[cfg(not(windows))]
        let played = {
            let _ = (sound.url, sound.volume);
            false
        };
        Ok(Played { played })
    });
}

/// 16-bit PCM, as the asset cache's sounds are written (crates/brawl_assets).
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
#[derive(Debug, PartialEq)]
pub struct Wav {
    pub channels: u16,
    pub rate: u32,
    pub samples: Vec<i16>,
}

/// Reads a RIFF file of 16-bit PCM; None for anything else.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn read_wav(bytes: &[u8]) -> Option<Wav> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let u16_at = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let mut format = None;
    let mut rest = &bytes[12..];
    loop {
        let id = rest.get(..4)?;
        let len = u32_at(rest, 4)? as usize;
        let body = &rest[8..];
        if id == b"fmt " {
            let (kind, channels, rate, bits) = (u16_at(body, 0)?, u16_at(body, 2)?, u32_at(body, 4)?, u16_at(body, 14)?);
            if kind != 1 || bits != 16 || !(1..=2).contains(&channels) || rate == 0 {
                return None;
            }
            format = Some((channels, rate));
        } else if id == b"data" {
            let (channels, rate) = format?;
            let data = &body[..len.min(body.len())];
            let mut samples: Vec<i16> = data.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect();
            samples.truncate(samples.len() / channels as usize * channels as usize);
            return Some(Wav { channels, rate, samples });
        }
        // A chunk of an odd length has a byte of padding.
        rest = body.get(len + (len & 1)..)?;
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn scale(samples: &mut [i16], volume: f32) {
    let volume = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 0.0 };
    for sample in samples {
        *sample = (f32::from(*sample) * volume).round() as i16;
    }
}

/// The sound at an address in the asset cache.
#[cfg(any(windows, target_os = "linux"))]
pub fn read_asset(address: &str) -> anyhow::Result<Wav> {
    use anyhow::{bail, Context};
    let (_, host) = crate::window::app().context("the app has not started")?;
    let uri: http::Uri = address.parse()?;
    if uri.scheme_str() != Some(crate::protocols::GAME_ASSET_SCHEME) {
        bail!("{address} is not in the asset cache");
    }
    let served = crate::protocols::serve(host, address, crate::protocols::GAME_ASSET_SCHEME, uri.host(), uri.path())
        .filter(|served| served.status == 200)
        .with_context(|| format!("{address} could not be read"))?;
    read_wav(&served.body).with_context(|| format!("{address} is not 16-bit PCM"))
}

#[cfg(windows)]
pub use player::open;

#[cfg(windows)]
mod player {
    use super::{read_asset, scale, Play, Wav};
    use anyhow::{anyhow, Result};
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;
    use tokio::sync::oneshot;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVE_FORMAT_PCM,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

    /// How much of a sound Windows holds at a time (in 100 ns), and how often more is given.
    const BUFFER: i64 = 5_000_000;
    const TICK: Duration = Duration::from_millis(50);

    /// A stream of `wav`'s format on the default device, holding `buffer` (in 100 ns), and the frames it holds.
    pub fn open(wav: &Wav, buffer: i64) -> windows::core::Result<(IAudioClient, IAudioRenderClient, u32)> {
        let block = wav.channels * 2;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: wav.channels,
            nSamplesPerSec: wav.rate,
            nAvgBytesPerSec: wav.rate * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: COM calls on the calling thread's apartment; `format` outlives the call that reads it.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            // No session of its own: the process's, whose volume Windows keeps.
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, buffer, 0, &format, None)?;
            let (render, capacity) = (client.GetService()?, client.GetBufferSize()?);
            Ok((client, render, capacity))
        }
    }

    struct Request {
        url: String,
        wav: Wav,
        started: oneshot::Sender<Result<()>>,
    }

    /// The thread that plays, from the first sound on.
    static THREAD: Mutex<Option<mpsc::Sender<Request>>> = Mutex::new(None);

    /// Answers once the sound has started, or with why it has not.
    pub async fn play(sound: Play) -> Result<()> {
        let Play { url, volume } = sound;
        let address = url.clone();
        let wav = tokio::task::spawn_blocking(move || {
            let mut wav = read_asset(&address)?;
            scale(&mut wav.samples, volume);
            anyhow::Ok(wav)
        })
        .await??;
        let (started, answer) = oneshot::channel();
        send(Request { url, wav, started })?;
        answer.await.map_err(|_| anyhow!("the sound thread ended"))?
    }

    fn send(request: Request) -> Result<()> {
        let mut thread = THREAD.lock().unwrap();
        let request = match thread.as_ref() {
            Some(sender) => match sender.send(request) {
                Ok(()) => return Ok(()),
                Err(mpsc::SendError(request)) => request,
            },
            None => request,
        };
        let (sender, requests) = mpsc::channel();
        std::thread::Builder::new().name("sounds".into()).spawn(move || run(&requests))?;
        let _ = sender.send(request);
        *thread = Some(sender);
        Ok(())
    }

    /// A sound that plays: a stream of its own, in its own format (Windows converts and mixes).
    struct Voice {
        url: String,
        client: IAudioClient,
        render: IAudioRenderClient,
        /// The frames the stream holds at most.
        capacity: u32,
        channels: usize,
        samples: Vec<i16>,
        /// The samples given so far.
        given: usize,
    }

    impl Voice {
        fn start(url: String, wav: Wav) -> windows::core::Result<Self> {
            let (client, render, capacity) = open(&wav, BUFFER)?;
            let mut voice = Voice { url, client, render, capacity, channels: wav.channels as usize, samples: wav.samples, given: 0 };
            voice.feed()?;
            // SAFETY: a stream of this thread's.
            unsafe { voice.client.Start()? };
            Ok(voice)
        }

        /// Gives the stream what it has room for; false once all of the sound was heard.
        fn feed(&mut self) -> windows::core::Result<bool> {
            let left = &self.samples[self.given..];
            // SAFETY: GetBuffer's memory holds the frames asked for (never more than are free), until ReleaseBuffer.
            unsafe {
                let waiting = self.client.GetCurrentPadding()?;
                if left.is_empty() {
                    return Ok(waiting > 0);
                }
                let frames = (left.len() / self.channels).min(self.capacity.saturating_sub(waiting) as usize);
                if frames > 0 {
                    let to = self.render.GetBuffer(frames as u32)?;
                    std::ptr::copy_nonoverlapping(left.as_ptr().cast::<u8>(), to, frames * self.channels * 2);
                    self.render.ReleaseBuffer(frames as u32, 0)?;
                    self.given += frames * self.channels;
                }
            }
            Ok(true)
        }
    }

    fn run(requests: &mpsc::Receiver<Request>) {
        // SAFETY: this thread's own apartment, for as long as the launcher runs.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut playing: Vec<Voice> = Vec::new();
        // The last sound's stream, stopped: the launcher stays in the volume mixer while it is held, so its volume can
        // be set after the sound is over.
        let mut _last: Option<Voice> = None;
        loop {
            let request = if playing.is_empty() {
                match requests.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            } else {
                requests.recv_timeout(TICK).ok()
            };
            if let Some(Request { url, wav, started }) = request {
                // The same sound again starts over.
                playing.retain(|voice| voice.url != url);
                let _ = started.send(match Voice::start(url, wav) {
                    Ok(voice) => {
                        playing.push(voice);
                        Ok(())
                    }
                    Err(err) => Err(err.into()),
                });
            }
            for mut voice in std::mem::take(&mut playing) {
                // An error: its device is gone, and the sound with it.
                if voice.feed().unwrap_or(false) {
                    playing.push(voice);
                } else {
                    // SAFETY: a stream of this thread's.
                    let _ = unsafe { voice.client.Stop() };
                    _last = Some(voice);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(kind: u16, bits: u16, before_data: &[u8], samples: &[i16]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        out.extend(16u32.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(16000u32.to_le_bytes());
        out.extend(32000u32.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend(before_data);
        out.extend(b"data");
        out.extend((samples.len() as u32 * 2).to_le_bytes());
        out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    #[test]
    fn reads_16_bit_pcm() {
        let expected = Some(Wav { channels: 1, rate: 16000, samples: vec![1, -2, 300] });
        assert_eq!(read_wav(&wav(1, 16, b"", &[1, -2, 300])), expected);
        // Another chunk first, of an odd length.
        assert_eq!(read_wav(&wav(1, 16, b"LIST\x03\0\0\0abc\0", &[1, -2, 300])), expected);
    }

    #[test]
    fn leaves_other_files_to_the_page() {
        assert_eq!(read_wav(&wav(3, 16, b"", &[1])), None);
        assert_eq!(read_wav(&wav(1, 24, b"", &[1])), None);
        assert_eq!(read_wav(b"Not found"), None);
        assert_eq!(read_wav(b"RIFF\0\0\0\0WAVE"), None);
    }

    #[test]
    fn scales_to_the_volume() {
        let mut samples = [1000, -1000, i16::MIN];
        scale(&mut samples, 0.15);
        assert_eq!(samples, [150, -150, -4915]);
        scale(&mut samples, f32::NAN);
        assert_eq!(samples, [0, 0, 0]);
    }
}
