//! The speakers on Windows: the default output fed from the core's deck, the core told at every
//! piece which frame the device plays and when (its own clock), so that the picture keeps to what
//! is heard however far the speakers are behind. (The library the other systems' speakers go
//! through tells, here, how large each piece is in place of how long it takes to be heard.) The
//! default output gone or another chosen, its place is taken by the new one.

#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tooncraft_core::SoundOut;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};
use windows::core::{Owned, Result, w};

/// The deck's two channels of floating samples, interleaved.
const CHANNELS: u16 = 2;
const FRAME: u16 = CHANNELS * 4;
const FLOAT: u16 = 3;
/// The quickest output taken (the deck's most); the system makes the rest of a quicker one.
const MOST_RATE: u32 = 192_000;
/// How often the default output is looked up, and how long after one failed the next is tried.
const LOOK: Duration = Duration::from_secs(2);

/// The speakers while this lives.
pub struct Output {
    over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Output {
    /// Starts the system's default output, reading `out`.
    pub fn start(out: Arc<SoundOut>) -> std::result::Result<Output, String> {
        let over = Arc::new(AtomicBool::new(false));
        let (tell, started) = mpsc::channel();
        let end = over.clone();
        let thread = std::thread::Builder::new()
            .name("sound output".into())
            .spawn(move || run(&out, &end, tell))
            .map_err(|e| e.to_string())?;
        started.recv().unwrap_or_else(|_| Err("its thread ended".to_owned()))?;
        Ok(Output { over, thread: Some(thread) })
    }

    /// Whether it plays no more (its thread takes a lost device's place by itself while it runs).
    pub fn is_lost(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The thread: one output after another until it is `over`; `tell` hears whether the first started.
fn run(out: &SoundOut, over: &AtomicBool, tell: mpsc::Sender<std::result::Result<(), String>>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // ahead of the rest of the app: a piece not ready in time is a gap in the sound
    let mut task = 0;
    let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task) };
    let mut first = Some(tell);
    let mut failed = false;
    while !over.load(Ordering::Relaxed) {
        let played = play(out, over, || {
            failed = false;
            if let Some(tell) = first.take() {
                let _ = tell.send(Ok(()));
            }
        });
        let Err(e) = played else { continue };
        if let Some(tell) = first.take() {
            let _ = tell.send(Err(e.message()));
            return;
        }
        if !failed {
            log::warn!("sound output: {e}");
            failed = true;
        }
        let next = Instant::now() + LOOK;
        while Instant::now() < next && !over.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Plays `out` on the default output until it is `over`, fails or is no longer the default one;
/// `started` is called once it runs.
fn play(out: &SoundOut, over: &AtomicBool, started: impl FnOnce()) -> Result<()> {
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let device = unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole)? };
    let name = name_of(&device)?;
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let rate = unsafe {
        let mix = client.GetMixFormat()?;
        let rate = (*mix).nSamplesPerSec;
        CoTaskMemFree(Some(mix.cast()));
        rate.clamp(8_000, MOST_RATE)
    };
    let format = WAVEFORMATEX {
        wFormatTag: FLOAT,
        nChannels: CHANNELS,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * u32::from(FRAME),
        nBlockAlign: FRAME,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // (the system mixes the two channels to what the speakers are)
    let how = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, how, 0, 0, &format, None)? };
    let size = unsafe { client.GetBufferSize()? };
    let wanted = unsafe { Owned::new(CreateEventW(None, false, false, None)?) };
    unsafe { client.SetEventHandle(*wanted)? };
    let buffer: IAudioRenderClient = unsafe { client.GetService()? };
    let clock: IAudioClock = unsafe { client.GetService()? };
    let units = unsafe { clock.GetFrequency()? };
    out.set_output(rate, f64::from(size) / f64::from(rate));
    let fill = |frames: u32| -> Result<()> {
        let samples = out.render_f32(frames);
        unsafe {
            let to = buffer.GetBuffer(frames)?;
            let n = samples.len().min(frames as usize * usize::from(CHANNELS));
            std::ptr::copy_nonoverlapping(samples.as_ptr(), to.cast::<f32>(), n);
            buffer.ReleaseBuffer(frames, 0)
        }
    };
    fill(size)?;
    unsafe { client.Start()? };
    started();
    log::info!("sound output: {rate} Hz, a buffer of {} ms", size * 1000 / rate);
    let mut looked = Instant::now();
    while !over.load(Ordering::Relaxed) {
        unsafe { WaitForSingleObject(*wanted, 200) };
        let (mut at, mut when) = (0, 0);
        unsafe { clock.GetPosition(&mut at, Some(&mut when))? };
        if let Some((frame, age)) = heard(at, units, rate, when, now()) {
            out.presented(frame, age);
        }
        let free = size.saturating_sub(unsafe { client.GetCurrentPadding()? });
        if free > 0 {
            fill(free)?;
        }
        if looked.elapsed() >= LOOK {
            looked = Instant::now();
            let default = unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole)? };
            if name_of(&default)? != name {
                break;
            }
        }
    }
    unsafe { client.Stop() }
}

/// What the system calls an output.
fn name_of(device: &IMMDevice) -> Result<String> {
    unsafe {
        let id = device.GetId()?;
        let name = String::from_utf16_lossy(id.as_wide());
        CoTaskMemFree(Some(id.as_ptr().cast()));
        Ok(name)
    }
}

/// The processor's clock as the device's tells it: in hundreds of nanoseconds.
fn now() -> u64 {
    let (mut count, mut second) = (0i64, 0i64);
    let told = unsafe { QueryPerformanceCounter(&mut count).and(QueryPerformanceFrequency(&mut second)) };
    if told.is_err() || second <= 0 {
        return 0;
    }
    u64::try_from(i128::from(count) * 10_000_000 / i128::from(second)).unwrap_or(0)
}

/// The frame heard and how long ago, by the device's clock: `at` in `units` a second, read `when`
/// (hundreds of nanoseconds, as `now`). None before the first is.
fn heard(at: u64, units: u64, rate: u32, when: u64, now: u64) -> Option<(u64, f64)> {
    if at == 0 || units == 0 || when == 0 {
        return None;
    }
    let frame = u128::from(at) * u128::from(rate) / u128::from(units);
    Some((u64::try_from(frame).ok()?, now.saturating_sub(when) as f64 * 1e-7))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_devices_clock_tells_the_frame_heard() {
        // units of bytes (8 a frame) at 48 kHz: a second in, read 3 ms ago
        assert_eq!(heard(384_000, 384_000, 48_000, 5_000_000, 5_030_000), Some((48_000, 0.003)));
        // an output that counts in its own units, for days
        assert_eq!(heard(u64::MAX / 2, 10_000_000, 192_000, 9, 9).map(|h| h.1), Some(0.0));
        assert_eq!(heard(0, 384_000, 48_000, 5, 6), None);
        assert_eq!(heard(1, 0, 48_000, 5, 6), None);
    }

    /// On a real output (silent): `cargo test -p tooncraft-desktop real_output -- --ignored --nocapture`.
    #[test]
    #[ignore = "wants a sound output"]
    fn a_real_output_tells_how_far_it_is_behind() {
        let out = Arc::new(SoundOut::default());
        let output = Output::start(out.clone()).unwrap();
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(500));
            let l = out.latency().unwrap();
            println!("{} Hz: given sound is heard {:.1} ms later, told {}", out.rate(), l.seconds * 1000.0, l.told);
            assert!(l.told && l.seconds > 0.0 && l.seconds < 1.0);
        }
        drop(output);
    }
}
