//! The app's log on Android: the system's log, and once the app names its folder
//! ([`set_log_folder`]) a file there as well: `tooncraft.log` for this run, `tooncraft.previous.log`
//! for the one before, so that what happened before a crash or a freeze is still there to send when
//! the app is started again. Each run's file is bounded ([`LOG_FILE_MOST`]). The interface's own
//! lines (a stalled thread, the system short of memory, how pens arrive) come in through
//! [`log_line`], so that one log holds everything. (The desktop app keeps its own file the same
//! way.)
//!
//! Also the app thread's watch ([`ThreadWatch`]): when the interface's thread has kept a question
//! waiting [`WATCH_STALL_MS`], the log says so with where it was, and how long it was gone once it
//! answers. A log sent after the system closed the app as not responding then says why.
//!
//! Each run's log tells the device first ([`log_device`]), then how the run before ended
//! ([`run_end`]; on Android also as the system says, [`tell_last_runs`]); the window's GPU keeps a
//! record of how far its start got ([`GPU_START_RECORD`]). Help's Share Log hands both runs' logs
//! on as one text file (see [`share`]).
//!
//! The run's worst moments (its slowest frames and stalls, with what the app was doing) are told
//! as one summary when the app goes to the background or closes ([`worst`]). The last things the
//! person did are kept for a crash's lines and the next run's word on this one ([`actions`]).
//!
//! What happens often goes in as notes, each kind bounded (see [`notes`]): each stroke and odd
//! input from the pointers ([`input`]), what the interface opens and closes and its slow frames
//! ([`interface`]). A slow frame's line names the effects it made and the plugin calls that ran
//! meanwhile, with their times ([`frame_costs`]). Each stroke's line tells its lag, the whole way
//! from the pen to the screen ([`stroke_lag`]); the touches' last presses and lifts go in with a
//! slow frame, a stroke that lagged, a stall and a crash ([`touch_ring`]).

pub(crate) mod actions;
pub mod desktop_start;
pub mod device;
pub(crate) mod frame_costs;
pub(crate) mod gpu_memory;
pub(crate) mod input;
pub(crate) mod interface;
pub mod notes;
pub(crate) mod on_screen;
mod runs;
#[cfg_attr(not(target_os = "android"), allow(unused_imports))]
pub(crate) use runs::{gl_first, never_drew_let_go};
pub(crate) mod settings_told;
pub mod share;
pub(crate) mod stroke_lag;
pub(crate) mod touch_ring;
pub mod trail;
pub(crate) mod work;
pub(crate) mod worst;

pub use actions::ACTIONS_MOST;
pub use device::{
    AxisRange, DisplayFacts, InputDeviceChange, InputDeviceFacts, display_changed, log_input_device,
    log_input_device_removed, log_power_save, log_storage, log_thermal, set_free_space, tell_free_space, thermal_word,
};
pub use interface::slow_frame_ms;
pub(crate) use notes::note_and_trail;
pub use notes::{Limit, RUN_MOST, log_note, note, note_warning, note_with, tell_left_out};
pub use runs::{
    CLOSED, CRASHED, DeviceFacts, GPU_START_RECORD, GpuStart, RECORD_LEFT, REOPENED, RUN_BEFORE, RunExit, SYSTEM_SAYS,
    device_lines, gpu_start, log_app_closed, log_app_reopened, log_crash, log_device, run_end, tell_last_runs,
};
pub use share::{SHARED_LOG_FILE, share_log_failed, shared_log, shared_log_name, write_log_to_share, write_shared_log};
pub use trail::{TRAIL_MOST, tell_trail, trail, trail_replacing};
pub use worst::{WORST_MOST, log_app_in_background, tell_worst};

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

/// This run's log file, in the folder the app names.
pub const LOG_FILE: &str = "tooncraft.log";
/// The run before's.
pub const PREVIOUS_LOG_FILE: &str = "tooncraft.previous.log";
/// The most a run's log file takes, bytes; past it one last line says so and the rest goes to the
/// system's log alone.
pub const LOG_FILE_MOST: u64 = 8 << 20;

/// A run's log file: written line by line, up to its bound.
pub(crate) struct LogFile {
    file: File,
    written: u64,
    most: u64,
    full: bool,
}

impl LogFile {
    /// This run's file in `dir`, started afresh (the run before's kept beside it), at most `most`
    /// bytes.
    pub(crate) fn open(dir: &Path, most: u64) -> std::io::Result<LogFile> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(LOG_FILE);
        if path.exists() {
            let _ = std::fs::rename(&path, dir.join(PREVIOUS_LOG_FILE));
        }
        let file = File::create(&path)?;
        Ok(LogFile { file, written: 0, most, full: false })
    }

    /// Writes `line` (and an end of line), unless the file is full; the first line past the bound
    /// says the rest isn't written.
    pub(crate) fn line(&mut self, line: &str) {
        if self.full {
            return;
        }
        let bytes = line.len() as u64 + 1;
        if self.written + bytes > self.most {
            self.full = true;
            let _ = writeln!(self.file, "(the log file is full at {} KB: the rest isn't written)", self.written >> 10);
            let _ = self.file.flush();
            return;
        }
        if writeln!(self.file, "{line}").is_ok() {
            self.written += bytes;
        }
    }
}

/// The file the log goes to as well, once its folder is named.
static FILE: Mutex<Option<(PathBuf, LogFile)>> = Mutex::new(None);

/// The folder the log's files are in (this run's, the run before's, the GPU start record), once
/// named: by [`set_log_folder`] (Android, whose file the core keeps) or [`log_kept_in`] (the
/// desktop, which keeps its own file there).
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder the log's files are in, once named.
pub fn log_folder() -> Option<PathBuf> {
    FOLDER.lock().clone()
}

/// The desktop app keeps its log in `dir` itself (`tooncraft.log`, the run before's beside it):
/// the GPU start record goes there too, Share Log reads both runs' logs from there, and the log
/// tells how the run before ended. Once a run.
pub fn log_kept_in(dir: &Path) {
    let first = FOLDER.lock().replace(dir.to_path_buf()).is_none();
    if first {
        runs::note_run_before(dir);
    }
}

/// The system's log and the file.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
struct AppLogger {
    system: Option<Box<dyn log::Log>>,
}

impl log::Log for AppLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if let Some(system) = &self.system {
            system.log(record);
        }
        let mut file = FILE.lock();
        if let Some((_, f)) = file.as_mut() {
            f.line(&format!(
                "{} {} {}: {}",
                clock(crate::unix_now_ms()),
                record.level(),
                record.target(),
                record.args()
            ));
        }
    }

    fn flush(&self) {
        if let Some((_, f)) = FILE.lock().as_mut() {
            let _ = f.file.flush();
        }
    }
}

/// The log, to `system` (the platform's own) and the file once named, with a panic written to it
/// (the platform drops what the standard error says); once.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn install(system: Option<Box<dyn log::Log>>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if log::set_boxed_logger(Box::new(AppLogger { system })).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let (level, text) = panic_told(info);
            log::log!(level, "{text}");
            log::logger().flush();
            if level == log::Level::Error {
                before(info);
            }
        }));
    });
}

/// A panic as both apps' hooks write it to the log: a crash, at error level ([`panic_text`]);
/// but wgpu's answer to a lost GPU device in a call ready for it
/// ([`tooncraft_gpu::lost_device_call`]: caught, and the app goes on) a warning, which no run's
/// end reads as a crash. The hook passes it on to the system's only at error level.
pub fn panic_told(info: &std::panic::PanicHookInfo<'_>) -> (log::Level, String) {
    if tooncraft_gpu::in_lost_device_call() {
        let said = info.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        return (log::Level::Warn, format!("the lost GPU device answered with a panic in wgpu, caught: {said}"));
    }
    (log::Level::Error, panic_text(info))
}

/// How many of a run's panics are written with the stack that led to them (after those, where
/// and what alone).
const PANICS_WITH_STACK: u32 = 5;

/// A panic's lines for the log, as both apps' hooks write them: where and what (`panic: panicked
/// at x.rs:3:9:` and the message), the thread it was on and how many this run, and the stack that
/// led there (for the run's first few).
pub fn panic_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    static PANICS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = PANICS.fetch_add(1, std::sync::atomic::Ordering::Relaxed).saturating_add(1);
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("with no name");
    let mut text = format!("panic: {info}\non the thread {name:?} (panic {n} this run)");
    if n <= PANICS_WITH_STACK {
        text.push_str(&format!("\nthe stack that led there:\n{}", std::backtrace::Backtrace::force_capture()));
        text.push_str(&actions::actions_block());
        let done = trail::trail_lines();
        if !done.is_empty() {
            text.push_str(&format!(
                "\nthe last {} things done, the oldest first:\n  {}",
                done.len(),
                done.join("\n  ")
            ));
        }
        // and the touches' last presses and lifts
        if let Some(touches) = touch_ring::recent("as the app crashed") {
            text.push('\n');
            text.push_str(&touches);
        }
    }
    text
}

/// The time of day (UTC) of `unix_ms`, to the millisecond: `14:03:07.250`.
pub(crate) fn clock(unix_ms: i64) -> String {
    let ms = unix_ms.rem_euclid(86_400_000);
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// The date (UTC) of `unix_ms`: `2026-11-29`.
pub(crate) fn date(unix_ms: i64) -> String {
    // days since 1970 to the civil calendar's year, month and day
    let z = unix_ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Keeps the log in a file in `dir` (the app's own folder) as well, from now on, the run before's
/// kept beside it (see the module's note); whether the file could be made. A second call for the
/// same folder keeps the file it has.
#[uniffi::export]
pub fn set_log_folder(dir: String) -> bool {
    // (the logger itself, if this comes before any session)
    #[cfg(target_os = "android")]
    crate::init_android_log();
    let dir = PathBuf::from(dir);
    let mut file = FILE.lock();
    if file.as_ref().is_some_and(|(d, _)| *d == dir) {
        return true;
    }
    match LogFile::open(&dir, LOG_FILE_MOST) {
        Ok(mut f) => {
            let now = crate::unix_now_ms();
            f.line(&format!("ToonCraft {} log, {} {} UTC", env!("TOONCRAFT_VERSION"), date(now), clock(now)));
            *file = Some((dir.clone(), f));
            // (the file's lock let go first: these lines go into it)
            drop(file);
            let first = FOLDER.lock().replace(dir.clone()).is_none();
            if first {
                runs::note_run_before(&dir);
            }
            true
        }
        Err(e) => {
            drop(file);
            log::warn!("the log file in {} couldn't be made: {e}", dir.display());
            false
        }
    }
}

/// Where this run's log file is, once there is one.
#[uniffi::export]
pub fn log_file_path() -> Option<String> {
    FILE.lock().as_ref().map(|(dir, _)| dir.join(LOG_FILE).to_string_lossy().into_owned())
}

/// How bad a line of the interface's is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

/// A line of the interface's own (`what` says where from) for the log.
#[uniffi::export]
pub fn log_line(level: LogLevel, what: String, text: String) {
    match level {
        LogLevel::Info => log::info!(target: "interface", "{what}: {text}"),
        LogLevel::Warning => log::warn!(target: "interface", "{what}: {text}"),
        LogLevel::Error => log::error!(target: "interface", "{what}: {text}"),
    }
}

/// The window's surface gave no picture to draw into, or couldn't be set up (`said`: what it said,
/// and what was done): a note, bounded.
pub fn surface_trouble(said: &str) {
    note_with(log::Level::Warn, "surface", Limit::DEFAULT, &format!("the window's surface: {said}"));
}

/// What the window's surface said, asked for a picture to draw into, in the log's words.
pub fn surface_said(got: &tooncraft_gpu::wgpu::CurrentSurfaceTexture) -> &'static str {
    use tooncraft_gpu::wgpu::CurrentSurfaceTexture as T;
    match got {
        T::Success(_) => "a picture",
        T::Suboptimal(_) => "a picture, its setup no longer the best",
        T::Timeout => "no picture in time (the GPU busy)",
        T::Occluded => "no picture: the window is hidden",
        T::Outdated => "no picture: its setup is out of date",
        T::Lost => "no picture: it was lost",
        T::Validation => "no picture: it isn't set up",
    }
}

/// How often the interface's thread is asked to answer, ms.
pub const WATCH_LOOK_MS: u64 = 50;
/// How long it may keep the question waiting before that is told, ms.
pub const WATCH_STALL_MS: u64 = 250;
/// Stalls in the log: the first thirty, then one a minute (five saved up).
const STALLS: Limit = Limit { first: 30, every: std::time::Duration::from_secs(60), saved: 5 };

/// What a look at the interface's thread found worth telling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WatchTold {
    /// It hasn't answered for `ms`.
    Stalled { ms: u64 },
    /// It answered again after `ms` without.
    Answered { ms: u64 },
}

/// The watch on the interface's thread: told at each look the time and when the thread last
/// answered, it says when a stall is worth telling: once it has lasted [`WATCH_STALL_MS`] (once,
/// however long it goes on), and once the thread answers again after one told.
#[derive(Debug, Default, uniffi::Object)]
pub struct ThreadWatch {
    /// When the stall being told began (its last answer before it), if one is.
    since: Mutex<Option<u64>>,
}

#[uniffi::export]
impl ThreadWatch {
    #[uniffi::constructor]
    pub fn new() -> Arc<ThreadWatch> {
        Arc::new(ThreadWatch::default())
    }

    /// A look at `now_ms`, the thread having last answered at `answered_ms` (the same clock).
    pub fn look(&self, now_ms: u64, answered_ms: u64) -> Option<WatchTold> {
        let mut since = self.since.lock();
        match *since {
            Some(told) if answered_ms > told => {
                *since = None;
                Some(WatchTold::Answered { ms: answered_ms - told })
            }
            None if now_ms.saturating_sub(answered_ms) >= WATCH_STALL_MS => {
                *since = Some(answered_ms);
                Some(WatchTold::Stalled { ms: now_ms - answered_ms })
            }
            _ => None,
        }
    }

    /// Writes what a look found to the log: a stall with `stack`, where the thread is (its frames,
    /// one a line), or how long it was gone.
    pub fn tell(&self, told: WatchTold, stack: String) {
        let line = match told {
            WatchTold::Stalled { ms } => format!("the app's thread hasn't answered for {ms} ms; it is at:\n{stack}"),
            WatchTold::Answered { ms } => format!("the app's thread answered again after {ms} ms"),
        };
        note_with(log::Level::Warn, "stall", STALLS, &line);
        // with the touches' last presses and lifts
        if let WatchTold::Stalled { .. } = told {
            touch_ring::write("as the app's thread was kept from its input");
        }
        // one of the run's worst moments? (with what the canvas showed when last drawn)
        if let WatchTold::Answered { ms } = told {
            worst::offer(ms, worst::Moment::Stall, || worst::with_heat(worst::last_shown()));
        }
    }
}

/// [`WATCH_LOOK_MS`], for the interface.
#[uniffi::export]
pub fn watch_look_ms() -> u64 {
    WATCH_LOOK_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tooncraft-applog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn each_run_has_its_own_log_file_the_one_before_kept_and_each_is_bounded() {
        let d = dir("runs");
        let mut first = LogFile::open(&d, 1000).unwrap();
        first.line("run one");
        drop(first);
        let mut second = LogFile::open(&d, 100).unwrap();
        assert_eq!(std::fs::read_to_string(d.join(PREVIOUS_LOG_FILE)).unwrap(), "run one\n");
        // 40 lines of 10 bytes into a 100-byte file: ten lines, then the note, then nothing
        for i in 0..40 {
            second.line(&format!("line {i:04}"));
        }
        drop(second);
        let text = std::fs::read_to_string(d.join(LOG_FILE)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 11, "{text}");
        assert_eq!(lines[9], "line 0009");
        assert!(lines[10].starts_with("(the log file is full at 0 KB"), "{}", lines[10]);
        assert!(text.len() < 170, "{}", text.len());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_log_tells_the_date_and_time_of_day_in_utc() {
        // 2026-11-29 14:03:07.250 UTC
        let ms = 1_795_960_987_250;
        assert_eq!(date(ms), "2026-11-29");
        assert_eq!(clock(ms), "14:03:07.250");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400_000), "2000-02-29");
        assert_eq!(clock(-1), "23:59:59.999");
    }

    /// A panic's lines say where and what, the thread it was on and the stack that led there; the
    /// run's end read from them says where and what. wgpu's panic on a lost GPU device, in a call
    /// ready for it, is a warning instead, and the run's end no crash.
    #[test]
    fn a_panic_is_told_with_its_thread_and_stack() {
        static TOLD: Mutex<Option<String>> = Mutex::new(None);
        static LOST: Mutex<Option<(log::Level, String)>> = Mutex::new(None);
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(|info| {
            if std::thread::current().name() == Some("panic test") {
                *TOLD.lock() = Some(panic_text(info));
            } else if std::thread::current().name() == Some("lost device test") {
                *LOST.lock() = Some(panic_told(info));
            }
        }));
        // a device lost in a wait on it, simulated: wgpu's panic, caught, and the thread goes on
        let went_on = std::thread::Builder::new()
            .name("lost device test".into())
            .spawn(|| {
                let waited = tooncraft_gpu::lost_device_call(|| -> u32 {
                    std::panic::panic_any(
                        "Error in Device::poll: Validation Error\n\nCaused by:\n  Parent device is lost",
                    )
                });
                waited.is_none()
            })
            .unwrap()
            .join();
        let joined = std::thread::Builder::new()
            .name("panic test".into())
            .spawn(|| {
                actions::capture::captured(|| {
                    actions::remember("tool", "the eraser taken up");
                    panic!("the boom")
                })
            })
            .unwrap()
            .join();
        std::panic::set_hook(before);
        assert_eq!(went_on.ok(), Some(true), "the lost device's panic caught");
        let (level, lost) = LOST.lock().take().unwrap();
        assert_eq!(level, log::Level::Warn);
        assert!(lost.starts_with("the lost GPU device answered with a panic in wgpu, caught: panicked at "), "{lost}");
        assert!(lost.ends_with("Error in Device::poll: Validation Error Caused by: Parent device is lost"), "{lost}");
        let log = format!("14:03:07.250 WARN tooncraft_core::applog: {lost}\n");
        assert!(run_end(Some(&log)).starts_with("its log stops without the app closing"), "{}", run_end(Some(&log)));
        assert!(joined.is_err());
        let text = TOLD.lock().take().unwrap();
        assert!(text.starts_with("panic: panicked at "), "{text}");
        assert!(text.contains(":\nthe boom\non the thread \"panic test\" (panic "), "{text}");
        assert!(text.contains("\nthe stack that led there:\n"), "{text}");
        // the last things the person did, after the stack
        let done = text.split_once("\nthe last thing the person did:\n  ").map(|(_, d)| d);
        assert!(done.is_some_and(|d| d.contains(" tool: the eraser taken up")), "{text}");
        let log = format!("14:03:07.250 ERROR tooncraft_core::applog: {text}\n");
        let end = run_end(Some(&log));
        assert!(end.starts_with("it crashed: panicked at ") && end.ends_with(": the boom"), "{end}");
    }

    #[test]
    fn a_thread_that_answers_tells_nothing() {
        let w = ThreadWatch::default();
        let mut now = 1_000;
        for _ in 0..100 {
            // answered just after each question, looked at half a second later
            let answered = now + 3;
            now += WATCH_LOOK_MS;
            assert_eq!(w.look(now, answered), None);
        }
    }

    #[test]
    fn a_stall_is_told_once_then_how_long_it_lasted() {
        let w = ThreadWatch::default();
        let answered = 10_000;
        // looked at each twentieth of a second while it doesn't answer: told once, at a quarter second
        let told: Vec<WatchTold> = (1..=12).filter_map(|i| w.look(answered + i * WATCH_LOOK_MS, answered)).collect();
        assert_eq!(told, [WatchTold::Stalled { ms: WATCH_STALL_MS }]);
        // it answers 6.2 s after its last answer: how long it was gone, then nothing
        assert_eq!(w.look(answered + 6_500, answered + 6_200), Some(WatchTold::Answered { ms: 6_200 }));
        assert_eq!(w.look(answered + 6_700, answered + 6_600), None);
        // a second freeze is told again
        assert_eq!(w.look(answered + 8_700, answered + 6_600), Some(WatchTold::Stalled { ms: 2_100 }));
        // a hitch shorter than the bound isn't
        let w = ThreadWatch::default();
        assert_eq!(w.look(1_000 + WATCH_STALL_MS - 1, 1_000), None);
        assert_eq!(w.look(1_000 + WATCH_STALL_MS + 100, 1_000 + WATCH_STALL_MS + 50), None);
    }
}
