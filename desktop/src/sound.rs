//! The desktop's sound services, as thin as they go: sound files decoded by the system (Media
//! Foundation on Windows, AVFoundation on Macs, ffmpeg on Linux: MP3, AAC, FLAC and movies' sound;
//! WAV and AIFF the core reads itself), the speakers fed from the core's deck, and the microphone handed to the
//! core while the Audio Recording sheet records. Everything that decides anything is in the core.

use std::path::Path;
#[cfg(not(windows))]
use std::sync::Arc;
use std::sync::mpsc::Sender;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
#[cfg(not(windows))]
use tooncraft_core::SoundOut;
use tooncraft_core::SoundSamples;

#[cfg(windows)]
mod speakers;
#[cfg(windows)]
pub use speakers::Output;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac;
// (checked on every system, used on Macs)
#[cfg(any(target_os = "macos", test))]
mod laid;
#[cfg(test)]
mod offset_tests;

/// Decodes the sound of the file at `path` (a sound file, or a movie's sound track) to 16-bit
/// samples at its own rate and channels.
pub fn decode(path: &Path) -> Result<SoundSamples, String> {
    system::decode(path)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::path::Path;

    use tooncraft_core::SoundSamples;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::HSTRING;

    pub fn decode(path: &Path) -> Result<SoundSamples, String> {
        decode_mf(path).map_err(|e| e.to_string())
    }

    fn decode_mf(path: &Path) -> windows::core::Result<SoundSamples> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        unsafe { MFStartup((MF_SDK_VERSION << 16) | MF_API_VERSION, MFSTARTUP_FULL)? };
        let out = read_all(path);
        let _ = unsafe { MFShutdown() };
        out
    }

    fn read_all(path: &Path) -> windows::core::Result<SoundSamples> {
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)? };
        // 16-bit samples at the file's own rate and channels
        let wanted = unsafe { MFCreateMediaType()? };
        unsafe {
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            reader.SetCurrentMediaType(stream, None, &wanted)?;
        }
        let format = || -> windows::core::Result<(u32, u16)> {
            let got = unsafe { reader.GetCurrentMediaType(stream)? };
            let rate = unsafe { got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? };
            let channels = unsafe { got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? };
            Ok((rate, u16::try_from(channels).unwrap_or(2)))
        };
        let (mut rate, mut channels) = format()?;
        let mut parts: Vec<SoundSamples> = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))? };
            // (AAC at a low rate is taken for twice its rate in stereo until its first block is decoded)
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                (rate, channels) = format()?;
            }
            if let Some(s) = sample {
                if parts.last().is_none_or(|p| (p.rate, p.channels) != (rate, channels)) {
                    parts.push(SoundSamples { rate, channels, samples: Vec::new() });
                }
                let buffer = unsafe { s.ConvertToContiguousBuffer()? };
                let mut data = std::ptr::null_mut();
                let mut len = 0u32;
                unsafe {
                    buffer.Lock(&mut data, None, Some(&mut len))?;
                    if let Some(p) = parts.last_mut() {
                        p.samples.extend_from_slice(std::slice::from_raw_parts(data, len as usize));
                    }
                    buffer.Unlock()?;
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        // (Media Foundation hands over the silence its encoder put before a sound too)
        let whole = SoundSamples::joined(parts).map(|s| s.as_the_file_tells(path));
        Ok(whole.unwrap_or(SoundSamples { rate, channels, samples: Vec::new() }))
    }
}

/// Linux: ffmpeg reads every sound the core doesn't.
#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    pub use super::piped::decode;
}

/// Macs: the system's own decoders, and ffmpeg for the sounds they don't take where it is
/// installed.
#[cfg(target_os = "macos")]
mod system {
    use std::path::Path;

    use tooncraft_core::SoundSamples;

    use crate::ffmpeg::kind;

    pub fn decode(path: &Path) -> Result<SoundSamples, String> {
        match super::mac::decode(path) {
            Ok(s) => {
                let frames = s.samples.len() / 2 / usize::from(s.channels.max(1));
                let seconds = frames as f64 / f64::from(s.rate.max(1));
                log::info!("the sound of a {} file read by the system: {seconds:.2} s at {} Hz", kind(path), s.rate);
                Ok(s)
            }
            Err(e) => {
                log::warn!("the sound of a {} file the system can't read: {e}", kind(path));
                if crate::ffmpeg::installed() { super::piped::decode(path) } else { Err(e) }
            }
        }
    }
}

/// Sounds through ffmpeg.
#[cfg(not(windows))]
mod piped {
    use std::path::Path;

    use tooncraft_core::SoundSamples;

    use crate::ffmpeg::{command, kind, said};

    pub fn decode(path: &Path) -> Result<SoundSamples, String> {
        let out = command("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            // (silence first for a movie's sound that starts after its pictures)
            .args(["-vn", "-af", "aresample=async=1:first_pts=0"])
            .args(["-f", "s16le", "-acodec", "pcm_s16le", "-ac", "2", "-ar", "44100", "-"])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| {
                log::warn!(
                    "the sound of a {} file needs ffmpeg, which couldn't be started: {:?}",
                    kind(path),
                    e.kind()
                );
                if e.kind() == std::io::ErrorKind::NotFound {
                    crate::video::NO_FFMPEG.to_owned()
                } else {
                    e.to_string()
                }
            })?;
        if !out.status.success() || out.stdout.is_empty() {
            let why = said(&out.stderr, &path.to_string_lossy());
            log::warn!("the sound of a {} file ffmpeg can't read: {why}", kind(path));
            return Err("the sound couldn't be read".to_owned());
        }
        log::info!("the sound of a {} file read by ffmpeg", kind(path));
        Ok(SoundSamples { rate: 44_100, channels: 2, samples: out.stdout })
    }
}

/// The speakers, fed from the core's deck while the open scene has sound.
#[cfg(not(windows))]
pub struct Output {
    _stream: cpal::Stream,
    /// The stream told of an error: its device is gone.
    lost: Arc<std::sync::atomic::AtomicBool>,
    /// The output it plays on, and when the system's default was last looked up.
    name: Option<String>,
    looked: std::cell::Cell<std::time::Instant>,
}

#[cfg(not(windows))]
impl Output {
    /// Starts the system's default output, reading `out`.
    pub fn start(out: Arc<SoundOut>) -> Result<Output, String> {
        let device = cpal::default_host().default_output_device().ok_or("no sound output")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let channels = usize::from(config.channels.max(1));
        // (a reckoning until the system says when each callback's frames are heard)
        out.set_output(config.sample_rate.0, 0.05);
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gone = lost.clone();
        let err = move |e: cpal::StreamError| {
            // (a device gone can tell so again and again)
            if !gone.swap(true, std::sync::atomic::Ordering::Relaxed) {
                log::warn!("sound output: {e}");
            }
        };
        let name = device.name().ok();
        // the deck's two channels on the first two; one channel hears both
        let fill = move |frames: usize, delay: Option<f64>| -> Vec<f32> {
            let stereo = out.render_f32_heard_in(u32::try_from(frames).unwrap_or(u32::MAX), delay);
            let mut v = vec![0f32; frames * channels];
            for (f, &[l, r]) in stereo.as_chunks::<2>().0.iter().enumerate() {
                if channels == 1 {
                    if let Some(o) = v.get_mut(f) {
                        *o = (l + r) * 0.5;
                    }
                } else if let Some(o) = v.get_mut(f * channels..f * channels + 2) {
                    o.copy_from_slice(&[l, r]);
                }
            }
            v
        };
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let v = fill(data.len() / channels, delay_of(info));
                    for (o, s) in data.iter_mut().zip(v) {
                        *o = s;
                    }
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &config,
                move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                    let v = fill(data.len() / channels, delay_of(info));
                    for (o, s) in data.iter_mut().zip(v) {
                        *o = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            ),
            other => return Err(format!("sound output format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output { _stream: stream, lost, name, looked: std::cell::Cell::new(std::time::Instant::now()) })
    }

    /// Whether it is to be started again: its device gone, or no longer the system's default
    /// (looked up every two seconds).
    pub fn is_lost(&self) -> bool {
        if self.lost.load(std::sync::atomic::Ordering::Relaxed) {
            return true;
        }
        if self.looked.get().elapsed() < std::time::Duration::from_secs(2) {
            return false;
        }
        self.looked.set(std::time::Instant::now());
        let default = cpal::default_host().default_output_device().and_then(|d| d.name().ok());
        default.is_some() && default != self.name
    }
}

/// How long from the callback until the first frame it fills is heard, as the system says.
#[cfg(not(windows))]
fn delay_of(info: &cpal::OutputCallbackInfo) -> Option<f64> {
    let t = info.timestamp();
    t.playback.duration_since(&t.callback).map(|d| d.as_secs_f64())
}

/// The microphone, its samples (16-bit little-endian, with their rate and channels) sent to the
/// interface's thread to hand to the core while the Audio Recording sheet records.
pub struct Input {
    _stream: cpal::Stream,
}

impl Input {
    /// Starts the system's default input, its samples going to `to`.
    pub fn start(to: Sender<(Vec<u8>, u32, u16)>) -> Result<Input, String> {
        let device = cpal::default_host().default_input_device().ok_or("no microphone")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let (rate, channels) = (config.sample_rate.0, config.channels);
        let err = |e: cpal::StreamError| log::warn!("microphone: {e}");
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    let bytes =
                        data.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
                    let _ = to.send((bytes, rate, channels));
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    let _ = to.send((data.iter().flat_map(|v| v.to_le_bytes()).collect(), rate, channels));
                },
                err,
                None,
            ),
            other => return Err(format!("microphone format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Input { _stream: stream })
    }
}
