//! What a run's log says of the device and of how runs ended, and the GPU start record.
//!
//! - The device's summary opens each run's log ([`log_device`]: the app's version and build, the
//!   system, the device, its chip, memory and screen), from what each interface's system tells.
//! - Once the log's folder is named, the log says how the run before ended, as its log tells
//!   ([`run_end`]: it closed as it should, it crashed and with what, or its log just stops), and on
//!   Android how the system says the last runs ended ([`tell_last_runs`], from Android 11 on), with
//!   the trace the system kept of a run that stopped answering.
//! - The window's GPU keeps a record of how far its start got ([`GPU_START_RECORD`]: trying, its
//!   device made, a frame drawn), so that a start a driver took down says where it stopped; the
//!   record the run before left is told in this run's log.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use parking_lot::Mutex;

use super::{clock, date};

/// The GPU start record, in the log's folder: "trying", "<backend> made (<GPU>)" or "<backend>
/// drew (<GPU>)", and on a second line the app that kept it.
pub const GPU_START_RECORD: &str = "gpu-start.txt";

/// What this run's log says of the run before (Share Log's header finds the lines by these words):
/// how its log ends, the GPU start record it left, and how the system says it ended.
pub const RUN_BEFORE: &str = "the run before: ";
pub const RECORD_LEFT: &str = "GPU start record left by the run before: ";
pub const SYSTEM_SAYS: &str = "the system says the run before ended: ";
pub const DONE_BEFORE: &str = "in the run before, ";
const SYSTEM_SAYS_EARLIER: &str = "the system says an earlier run ended: ";

/// The line a run's log ends with when the app closes as it should.
pub const CLOSED: &str = "the app closed";
/// The app's screen was made again in the same run after it closed (Android keeps the process): a
/// close before it is no longer the run's end.
pub const REOPENED: &str = "the app opened again";
/// What a crash in the interface's code that nothing caught begins with in the log.
pub const CRASHED: &str = "the app crashed: ";
/// What a panic begins with in the log (the panic hooks' line).
const PANIC: &str = "panic: ";

/// The most of what a crash said that is told of it, characters.
const SAID_MOST: usize = 300;
/// The most of a trace the system kept (a run that stopped answering) that goes in, bytes.
pub const TRACE_MOST: usize = 32 << 10;
/// The most of the run before's log read to tell how it ended (its end), bytes.
const READ_MOST: usize = 16 << 20;

/// What the device is, as its system tells, for the top of the log. Each interface fills in what
/// its system says; what it doesn't is left empty (or none).
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DeviceFacts {
    /// The app's version.
    pub version: String,
    /// Which build of it: "version code 199, debug" (Android), "release, windows x86_64".
    pub build: String,
    /// The system and its version: "Android 15 (API 35)", "Windows 10.0.26300".
    pub system: String,
    /// The device: maker, model, its name and the system's build of it; empty on a computer.
    pub device: String,
    /// The chip (processor) as the system names it; empty where it doesn't.
    pub chip: String,
    /// How many processor cores the app may run on.
    pub cores: u32,
    /// The instruction sets the device runs, and the one the app's library is for.
    pub abis: String,
    /// The device's memory and what is free of it now, bytes.
    pub memory_total: Option<u64>,
    pub memory_available: Option<u64>,
    /// The most the app may take (Android's heap for it), bytes.
    pub app_memory: Option<u64>,
    /// The system says memory is low now, or the device is one with little.
    pub memory_low: bool,
    /// The screen, in pixels; pixels to an interface unit; dots per inch; frames a second.
    pub screen_width: u32,
    pub screen_height: u32,
    pub density: f32,
    pub dpi: Option<u32>,
    pub refresh_hz: Option<f32>,
}

/// The device's summary as the log gives it, a line each: the app, the system, the device (if
/// named), the chip, the memory and the screen.
pub fn device_lines(f: &DeviceFacts) -> Vec<String> {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
    let mut lines = vec![format!("ToonCraft {} ({}), core {}", f.version, f.build, env!("TOONCRAFT_VERSION"))];
    let mut system = format!("system: {}", f.system);
    if !f.abis.is_empty() {
        system.push_str(&format!("; instruction sets {}", f.abis));
    }
    lines.push(system);
    if !f.device.is_empty() {
        lines.push(format!("device: {}", f.device));
    }
    let chip = if f.chip.is_empty() { "not told" } else { f.chip.as_str() };
    lines.push(format!("chip: {chip}, {} cores", f.cores));
    let mut memory = match (f.memory_total, f.memory_available) {
        (Some(t), Some(a)) => format!("memory: {}, {} available", gb(t), gb(a)),
        (Some(t), None) => format!("memory: {}", gb(t)),
        (None, Some(a)) => format!("memory: {} available", gb(a)),
        (None, None) => "memory: not told".to_owned(),
    };
    if f.memory_low {
        memory.push_str(" (low)");
    }
    if let Some(app) = f.app_memory {
        memory.push_str(&format!("; the app may take {} MB", app >> 20));
    }
    lines.push(memory);
    let mut screen = format!("screen: {} × {} px", f.screen_width, f.screen_height);
    if f.density > 0.0 {
        screen.push_str(&format!(
            ", {:.2} px a unit ({} × {})",
            f.density,
            (f.screen_width as f32 / f.density).round(),
            (f.screen_height as f32 / f.density).round()
        ));
    }
    if let Some(dpi) = f.dpi {
        screen.push_str(&format!(", {dpi} dpi"));
    }
    if let Some(hz) = f.refresh_hz {
        screen.push_str(&format!(", {hz:.0} Hz"));
    }
    lines.push(screen);
    lines
}

/// The device's summary into the log (see [`device_lines`]).
#[uniffi::export]
pub fn log_device(facts: DeviceFacts) {
    for line in device_lines(&facts) {
        log::info!(target: "device", "{line}");
    }
}

/// A crash nothing caught in the interface's code (`text`: where, and its stack), into the log
/// before the system's own handler ends the app.
#[uniffi::export]
pub fn log_crash(text: String) {
    log::error!(target: "crash", "{}", crash_text(&text));
    log::logger().flush();
}

/// A crash's lines in the log: [`CRASHED`], what the interface said of it (`text`), the last
/// things the person did, and the touches' last presses and lifts.
pub(crate) fn crash_text(text: &str) -> String {
    let touches = super::touch_ring::recent("as the app crashed").map(|t| format!("\n{t}")).unwrap_or_default();
    format!("{CRASHED}{text}{}{touches}", super::actions::actions_block())
}

/// The app closes as it should: the log's last line says so, so that the next run can tell.
#[uniffi::export]
pub fn log_app_closed() {
    super::tell_worst("the app closed");
    super::tell_left_out("this run");
    log::info!(target: "runs", "{CLOSED}");
    log::logger().flush();
}

/// The app's screen is made again in a run whose screen closed (see [`REOPENED`]).
#[uniffi::export]
pub fn log_app_reopened() {
    log::info!(target: "runs", "{REOPENED}");
}

/// How a run ended, as its log (`log`) tells: it closed as it should, it crashed (and what the
/// crash said), or its log stops with neither; or that there is no log of it.
pub fn run_end(log: Option<&str>) -> String {
    let Some(log) = log.filter(|l| !l.trim().is_empty()) else { return "no log of it".to_owned() };
    let mut closed = None;
    let mut crash = None;
    let mut crashes = 0u32;
    let lines: Vec<&str> = log.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let Some((level, message)) = message_of(line) else { continue };
        if message == CLOSED {
            closed = Some(i);
        } else if message == REOPENED {
            closed = None;
        } else if level == "ERROR"
            && let Some(first) = message.strip_prefix(CRASHED).or_else(|| message.strip_prefix(PANIC))
        {
            // a panic's first line says where ("panicked at x.rs:3:9:"), the next what
            let mut said = first.trim().to_owned();
            if said.ends_with(':')
                && let Some(next) = lines.get(i + 1).filter(|l| message_of(l).is_none())
            {
                said = format!("{said} {}", next.trim());
            }
            crash = Some((i, said));
            crashes += 1;
        }
    }
    let said = |s: &str| s.chars().take(SAID_MOST).collect::<String>();
    match (closed, crash) {
        (Some(c), Some((at, s))) if at > c => format!("it crashed: {}", said(&s)),
        (Some(_), Some((_, s))) => {
            format!("it closed as it should, after {crashes} panic or crash on the way (the last: {})", said(&s))
        }
        (Some(_), None) => "it closed as it should".to_owned(),
        (None, Some((_, s))) => format!("it crashed: {}", said(&s)),
        (None, None) => "its log stops without the app closing: the system or the person ended it, or a crash in \
                         native code or the GPU's driver took it with no word"
            .to_owned(),
    }
}

/// A log line's level and message, in either app's form: the core's (`14:03:07.250 INFO target:
/// message`) or the desktop's (`[2026-11-29T14:03:07Z INFO  target] message`); none for a line
/// that goes on a message above it.
fn message_of(line: &str) -> Option<(&str, &str)> {
    const LEVELS: [&str; 5] = ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"];
    if let Some(rest) = line.strip_prefix('[') {
        let (head, message) = rest.split_once("] ")?;
        let level = head.split_whitespace().nth(1)?;
        return LEVELS.contains(&level).then_some((level, message));
    }
    let mut parts = line.splitn(3, ' ');
    let time = parts.next()?;
    let level = parts.next()?;
    let (_, message) = parts.next()?.split_once(": ")?;
    (time.contains(':') && LEVELS.contains(&level)).then_some((level, message))
}

/// What this run's log says at its start of the run before, from the logs in `dir`: how its log
/// ends ([`RUN_BEFORE`]) and the GPU start record it left ([`RECORD_LEFT`]), if any.
pub(crate) fn run_before_lines(dir: &Path) -> Vec<String> {
    let before = super::share::read_bounded(&dir.join(super::PREVIOUS_LOG_FILE), 0, READ_MOST);
    let end = run_end(before.as_deref());
    let closed = end.starts_with("it closed as it should");
    let mut lines = vec![format!("{RUN_BEFORE}{end}")];
    // one that didn't close as it should: the last things the person did in it (a crash in native
    // code or the GPU's driver says nothing itself)
    let done = before.as_deref().filter(|_| !closed).map(super::actions::actions_in_log).unwrap_or_default();
    if !done.is_empty() {
        lines.push(format!("{DONE_BEFORE}{}", super::actions::done_words(&done)));
    }
    if let Some(record) = read_record(dir) {
        lines.push(format!("{RECORD_LEFT}{record}"));
    }
    lines
}

/// Tells in the log how the run before ended and the GPU start record it left (see
/// [`run_before_lines`]), off the caller's thread: the run before's log is read for it.
pub(crate) fn note_run_before(dir: &Path) {
    // (read here, before this run's canvas writes its own record over it, and kept with when it
    // was written for how the system says the runs ended: see tell_last_runs)
    let path = dir.join(GPU_START_RECORD);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Some(why) = gl_first_after(&text, env!("TOONCRAFT_VERSION")) {
            GL_FIRST.store(true, Ordering::Release);
            log::warn!(target: "runs", "{}", why.told());
        }
        let written = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok());
        *RECORD_AT_START.lock() = written.map(|at| (text, at));
    }
    let dir = dir.to_path_buf();
    let told = std::thread::Builder::new().name("tooncraft-runs".to_owned()).spawn(move || {
        for line in run_before_lines(&dir) {
            log::info!(target: "runs", "{line}");
        }
    });
    if let Err(e) = told {
        log::warn!("how the run before ended: {e}");
    }
}

/// The GPU start record in `dir`, as one line: "Vulkan drew (Adreno 750), kept by ToonCraft
/// 0.0.1"; none if there is none.
pub(crate) fn read_record(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(GPU_START_RECORD)).ok()?;
    record_shown(&text)
}

/// A GPU start record's text as one line (see [`read_record`]); none if it is empty.
pub(crate) fn record_shown(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let stage = lines.next()?;
    Some(match lines.next() {
        Some(by) => format!("{stage}, kept by {by}"),
        None => stage.to_owned(),
    })
}

/// Whether the canvas's GPU devices are made with OpenGL ES first (see [`gl_first_after`],
/// [`never_drew_let_go`] and [`stage_reached`]): the usual way first until then.
static GL_FIRST: AtomicBool = AtomicBool::new(false);

/// The stage the window's latest GPU start got to ([`GpuStart`] as a number, 0 for none) and
/// whether its device was OpenGL ES's.
static STAGE: AtomicU8 = AtomicU8::new(0);
static STAGE_GL: AtomicBool = AtomicBool::new(false);

/// The GPU start record the run before left, as this run found it at its start, and when it was
/// written (ms since 1970); none if there was none.
static RECORD_AT_START: Mutex<Option<(String, i64)>> = Mutex::new(None);

/// What the log says as the canvas's devices are made with OpenGL ES first from then on.
pub const GL_FIRST_TOLD: &str = "the GPU's usual way made a device that never drew a frame before the app or its window went: the canvas drawn with OpenGL ES from now on";

/// Why the canvas's devices are made with OpenGL ES first in this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlFirst {
    /// A device made the usual way never drew a frame before its run or window went.
    NeverDrew,
    /// The run before drew with OpenGL ES.
    DrewWithGl,
    /// The run that made the latest device the usual way crashed in native code, in front.
    CrashedOnUsual,
}

impl GlFirst {
    /// What the log says of it.
    pub(crate) fn told(self) -> &'static str {
        match self {
            GlFirst::NeverDrew => GL_FIRST_TOLD,
            GlFirst::DrewWithGl => "the run before drew the canvas with OpenGL ES: it is drawn with OpenGL ES again",
            GlFirst::CrashedOnUsual => {
                "the system says a run crashed in native code in front while its canvas was on the GPU's usual way: \
                 the canvas drawn with OpenGL ES from now on"
            }
        }
    }
}

/// Whether the canvas's GPU devices are made with OpenGL ES first.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn gl_first() -> bool {
    GL_FIRST.load(Ordering::Acquire)
}

/// Whether the GPU start record `text` left by the run before says to make the canvas's devices
/// with OpenGL ES first in this run (`version`: this app's): the same app made a device the usual
/// way that never drew a frame before the run ended (a driver that hangs or crashes before its
/// first frame, the canvas black and the app taken down as it is left), or the run before drew
/// with OpenGL ES (it came to it as the usual way failed). A record of another version tries the
/// usual way again.
pub(crate) fn gl_first_after(text: &str, version: &str) -> Option<GlFirst> {
    let stage = record_stage(text, version)?;
    if stage.starts_with("Gl ") {
        stage.starts_with("Gl drew (").then_some(GlFirst::DrewWithGl)
    } else {
        stage.contains(" made (").then_some(GlFirst::NeverDrew)
    }
}

/// The stage a GPU start record `text` says (its first line), if this app (`version`) kept it.
fn record_stage<'a>(text: &'a str, version: &str) -> Option<&'a str> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (stage, by) = (lines.next()?, lines.next()?);
    (by == format!("ToonCraft {version}")).then_some(stage)
}

/// Android's reason for a run that crashed in native code (`REASON_CRASH_NATIVE`), and the most an
/// app's importance may be for it to be in sight (`IMPORTANCE_VISIBLE`).
const CRASHED_IN_NATIVE_CODE: i32 = 5;
const IN_SIGHT: i32 = 200;

/// Whether the system's word on how the last runs ended (`runs`) says that the run that wrote the
/// GPU start record `record` (at `written`, ms since 1970) crashed in native code in front with its
/// latest device made the usual way, drawn or not (a driver that crashes on a later frame), so that
/// this app (`version`) makes its canvas's devices with OpenGL ES first. The first run to end after
/// the record was written is the one that wrote it (a run that made no device writes none). A
/// record of another version tries the usual way again, as [`gl_first_after`].
pub(crate) fn crashed_on_usual(record: &str, written: i64, version: &str, runs: &[RunExit]) -> bool {
    let Some(stage) = record_stage(record, version) else { return false };
    if stage.starts_with("Gl ") || !(stage.contains(" made (") || stage.contains(" drew (")) {
        return false;
    }
    runs.iter()
        .filter(|r| r.at_ms >= written)
        .min_by_key(|r| r.at_ms)
        .is_some_and(|end| end.reason == CRASHED_IN_NATIVE_CODE && end.importance <= IN_SIGHT)
}

/// The window was let go of while its render thread was still on a frame (see
/// `Session::detach_window`): if the device it made the usual way never drew a frame, the next
/// devices are made with OpenGL ES first (whether that started now).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn never_drew_let_go() -> bool {
    let made_usual = STAGE.load(Ordering::Acquire) != 3 && !STAGE_GL.load(Ordering::Acquire);
    if made_usual && !GL_FIRST.swap(true, Ordering::AcqRel) {
        log::warn!("{GL_FIRST_TOLD}");
        return true;
    }
    false
}

/// How far the window's GPU has got in its start (see [`gpu_start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuStart {
    /// Its device being made.
    Trying,
    /// Its device made.
    Made,
    /// A frame drawn and shown with it.
    Drew,
}

/// The GPU start record's text for `stage` on `backend` (wgpu's name for it) and the GPU `name`.
pub(crate) fn record_text(stage: GpuStart, backend: &str, name: &str) -> String {
    let stage = match stage {
        GpuStart::Trying => "trying".to_owned(),
        GpuStart::Made => format!("{backend} made ({name})"),
        GpuStart::Drew => format!("{backend} drew ({name})"),
    };
    format!("{stage}\nToonCraft {}\n", env!("TOONCRAFT_VERSION"))
}

/// The window's GPU got to `stage` in its start, its device OpenGL ES's if `gl`. Once OpenGL ES
/// drew the canvas (it came to it as the usual way failed), the next windows' devices are made with
/// it first, as the next run's are: the usual way tried again at each window kept the canvas
/// waiting anew each time a project was opened or the app come back to.
fn stage_reached(stage: GpuStart, gl: bool) {
    STAGE.store(
        match stage {
            GpuStart::Trying => 1,
            GpuStart::Drew => 3,
            GpuStart::Made => 2,
        },
        Ordering::Release,
    );
    STAGE_GL.store(gl, Ordering::Release);
    if gl && stage == GpuStart::Drew && !GL_FIRST.swap(true, Ordering::AcqRel) {
        log::info!("the canvas is drawn with OpenGL ES from now on");
    }
}

/// The window's GPU got to `stage` (with `gpu`, once its device is made): kept in the GPU start
/// record in the log's folder, so that a start that never gets further says where it stopped.
/// Nothing while the log has no folder.
pub fn gpu_start(stage: GpuStart, gpu: Option<&tooncraft_gpu::Gpu>) {
    let info = gpu.map(|g| g.adapter.get_info());
    stage_reached(stage, info.as_ref().is_some_and(|i| i.backend == tooncraft_gpu::wgpu::Backend::Gl));
    let Some(dir) = super::log_folder() else { return };
    let backend = info.as_ref().map_or_else(String::new, |i| format!("{:?}", i.backend));
    let name = info.as_ref().map_or("", |i| i.name.as_str());
    // (not written whole: a record cut short by a crash still says it was being written)
    if let Err(e) = std::fs::write(dir.join(GPU_START_RECORD), record_text(stage, &backend, name)) {
        log::warn!("the GPU start record: {e}");
    }
}

/// How one of the app's last runs ended, as Android keeps it (its `ApplicationExitInfo`).
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct RunExit {
    /// When, ms since 1970 (UTC).
    pub at_ms: i64,
    /// The system's reason, its status (the exit code or signal) and how much the app mattered then
    /// (its importance).
    pub reason: i32,
    pub status: i32,
    pub importance: i32,
    /// The memory it held then (proportional and resident), KB.
    pub pss_kb: u64,
    pub rss_kb: u64,
    /// What the system says of it, if anything.
    pub description: String,
    /// The trace the system kept of it as text (a run that stopped answering), if it is to be told.
    pub trace: Option<String>,
}

/// How the system says the last runs ended (`runs`, in any order), into the log: the newest as the
/// run before ([`SYSTEM_SAYS`]), the others as earlier runs, each with its trace if it has one.
#[uniffi::export]
pub fn tell_last_runs(runs: Vec<RunExit>) {
    let crashed = RECORD_AT_START
        .lock()
        .as_ref()
        .is_some_and(|(record, written)| crashed_on_usual(record, *written, env!("TOONCRAFT_VERSION"), &runs));
    for line in last_runs_lines(runs) {
        log::info!(target: "runs", "{line}");
    }
    if crashed && !GL_FIRST.swap(true, Ordering::AcqRel) {
        log::warn!(target: "runs", "{}", GlFirst::CrashedOnUsual.told());
    }
}

/// What [`tell_last_runs`] writes, a line each (a trace on the lines under its run's).
pub fn last_runs_lines(mut runs: Vec<RunExit>) -> Vec<String> {
    if runs.is_empty() {
        return vec!["the system knows of no run before".to_owned()];
    }
    runs.sort_by_key(|r| std::cmp::Reverse(r.at_ms));
    runs.iter()
        .enumerate()
        .map(|(i, run)| {
            let mut line = format!("{}{}", if i == 0 { SYSTEM_SAYS } else { SYSTEM_SAYS_EARLIER }, exit_words(run));
            if let Some(trace) = run.trace.as_deref().filter(|t| !t.trim().is_empty()) {
                // indented under its run's line, at most TRACE_MOST with the indents
                let indented: String = trace.lines().map(|l| format!("\n    {l}")).collect();
                line.push_str(&trimmed(&indented, TRACE_MOST));
            }
            line
        })
        .collect()
}

/// A run's end in words: when, why (a signal that ended it named), how much the app mattered then
/// and the memory it held.
fn exit_words(run: &RunExit) -> String {
    // a run a signal ended (reason 2) or that crashed in native code (5) has the signal as its status
    let signal = match run.reason {
        2 | 5 => signal_words(run.status).map_or_else(String::new, |s| format!(", {s}")),
        _ => String::new(),
    };
    let mut words = format!(
        "{} {} UTC, {} (reason {}, status {}{signal}), {} (importance {}), holding {} MB ({} MB resident)",
        date(run.at_ms),
        clock(run.at_ms),
        reason_words(run.reason),
        run.reason,
        run.status,
        importance_words(run.importance),
        run.importance,
        run.pss_kb >> 10,
        run.rss_kb >> 10
    );
    let description = run.description.trim();
    if !description.is_empty() {
        words.push_str(": ");
        words.push_str(description);
    }
    words
}

/// A signal by its number, as Linux numbers them: its name and what it means.
fn signal_words(signal: i32) -> Option<&'static str> {
    Some(match signal {
        3 => "SIGQUIT",
        4 => "SIGILL, a bad instruction",
        5 => "SIGTRAP, a trap (a check that failed)",
        6 => "SIGABRT, aborted",
        7 => "SIGBUS, a bad memory access",
        8 => "SIGFPE, an arithmetic fault",
        9 => "SIGKILL, killed",
        11 => "SIGSEGV, a bad memory access",
        15 => "SIGTERM, told to end",
        _ => return None,
    })
}

/// Android's reasons for a run's end (`ApplicationExitInfo.REASON_*`) in words.
fn reason_words(reason: i32) -> &'static str {
    match reason {
        0 => "not known",
        1 => "it ended itself",
        2 => "a signal ended it",
        3 => "the system ended it, short of memory",
        4 => "it crashed in Kotlin or Java",
        5 => "it crashed in native code",
        6 => "it stopped answering (ANR)",
        7 => "it failed to start",
        8 => "a permission was changed",
        9 => "the system ended it for taking too much",
        10 => "it was ended on request",
        11 => "it was stopped by hand (force stop)",
        12 => "something it needs ended",
        13 => "the system ended it (another reason)",
        14 => "the system froze it",
        15 => "the app was turned off or on",
        16 => "the app was updated",
        _ => "a reason this version doesn't know",
    }
}

/// How much the app mattered to the system (`RunningAppProcessInfo.IMPORTANCE_*`) in words.
fn importance_words(importance: i32) -> &'static str {
    match importance {
        100 => "in front",
        125 => "a foreground service",
        200 => "in sight",
        230 => "noticed",
        300 => "a service",
        325 => "in front with the screen off",
        350 => "unable to save its state",
        400 => "in the background",
        1000 => "gone",
        _ => "in between",
    }
}

/// `text`, or its start up to `most` bytes (to a line's end), with a line saying how much more
/// there was.
fn trimmed(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let start = text.get(..end).unwrap_or_default();
    let start = start.rfind('\n').and_then(|i| start.get(..i)).unwrap_or(start);
    format!("{start}\n[... {} KB more of it left out ...]", (text.len() - start.len()).div_ceil(1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// OpenGL ES drew the canvas after the usual way couldn't: the next window (a project opened,
    /// the app come back to) starts with it, not with the usual way's wait again. The usual way
    /// drawing, or an OpenGL ES device that hasn't drawn, changes nothing.
    #[test]
    fn a_canvas_drawn_with_opengl_es_starts_with_it_at_the_next_window() {
        stage_reached(GpuStart::Drew, false);
        stage_reached(GpuStart::Trying, true);
        stage_reached(GpuStart::Made, true);
        assert!(!gl_first());
        stage_reached(GpuStart::Drew, true);
        assert!(gl_first());
    }

    fn tablet() -> DeviceFacts {
        DeviceFacts {
            version: "0.0.1".into(),
            build: "version code 199, debug".into(),
            system: "Android 15 (API 35)".into(),
            device: "Lenovo TB321FU (TB321FU), build lenovo/TB321FU/x:15/AQ3A/1:user/release-keys".into(),
            chip: "QTI SM8650".into(),
            cores: 8,
            abis: "arm64-v8a, armeabi-v7a; the app's library: arm64-v8a".into(),
            memory_total: Some(11_600_000_000),
            memory_available: Some(5_240_000_000),
            app_memory: Some(512 << 20),
            memory_low: false,
            screen_width: 2560,
            screen_height: 1600,
            density: 2.0,
            dpi: Some(320),
            refresh_hz: Some(144.0),
        }
    }

    #[test]
    fn the_devices_summary_tells_the_app_system_device_chip_memory_and_screen_in_that_order() {
        let core = env!("TOONCRAFT_VERSION");
        assert_eq!(
            device_lines(&tablet()),
            [
                format!("ToonCraft 0.0.1 (version code 199, debug), core {core}"),
                "system: Android 15 (API 35); instruction sets arm64-v8a, armeabi-v7a; the app's library: arm64-v8a"
                    .to_owned(),
                "device: Lenovo TB321FU (TB321FU), build lenovo/TB321FU/x:15/AQ3A/1:user/release-keys".to_owned(),
                "chip: QTI SM8650, 8 cores".to_owned(),
                "memory: 11.6 GB, 5.2 GB available; the app may take 512 MB".to_owned(),
                "screen: 2560 × 1600 px, 2.00 px a unit (1280 × 800), 320 dpi, 144 Hz".to_owned(),
            ]
        );
        // a computer that tells less: no device line, the rest said as not told
        let pc = DeviceFacts {
            version: "0.0.1".into(),
            build: "release, windows x86_64".into(),
            system: "Windows 10.0.26300".into(),
            cores: 16,
            memory_low: true,
            screen_width: 2880,
            screen_height: 1800,
            density: 1.5,
            ..DeviceFacts::default()
        };
        let lines = device_lines(&pc);
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert_eq!(lines[1], "system: Windows 10.0.26300");
        assert_eq!(lines[2], "chip: not told, 16 cores");
        assert_eq!(lines[3], "memory: not told (low)");
        assert_eq!(lines[4], "screen: 2880 × 1800 px, 1.50 px a unit (1920 × 1200)");
    }

    /// A crash in the interface's code is told with the last things the person did under it, and
    /// the run's end read from it says what the crash said alone. The touches' last presses and
    /// lifts come after them, where there were any.
    #[test]
    fn a_crash_is_told_with_the_last_things_done() {
        use super::super::touch_ring;
        let (text, _) = touch_ring::capture::captured(|| {
            super::super::actions::capture::captured(|| {
                super::super::actions::remember("interface", "settings opened");
                super::super::actions::remember("plugin", "plugin jane.timer turned on");
                crash_text("uncaught on thread \"main\": java.lang.IllegalStateException: no")
            })
        });
        let (said, done) = text.split_once('\n').unwrap();
        assert_eq!(said, "the app crashed: uncaught on thread \"main\": java.lang.IllegalStateException: no");
        assert!(done.starts_with("the last 2 things the person did, the oldest first:\n  "), "{done}");
        assert!(done.ends_with(" plugin: plugin jane.timer turned on"), "{done}");
        let log = format!("14:03:07.250 ERROR crash: {text}\n");
        assert_eq!(run_end(Some(&log)), format!("it crashed: {}", said.trim_start_matches(CRASHED)));
        // a pen pressed before it: told after them
        let (text, _) = touch_ring::capture::captured(|| {
            let pen = touch_ring::Seen::Down {
                id: 2,
                kind: crate::touch::PointerKind::Pen,
                place: (500.0, 300.0),
                pressure: 0.5,
                late: 4.0,
            };
            touch_ring::took(Some(pen), None);
            crash_text("uncaught")
        });
        let touches = "\nthe last 1 touches (1 in this run so far), oldest first, as the app crashed:\n    -0.0 s  down #2 \
                       pen, pressure 0.50 at 500,300 px, taken 4.0 ms after its event";
        assert!(text.ends_with(touches), "{text}");
        let log = format!("14:03:07.250 ERROR crash: {text}\n");
        assert_eq!(run_end(Some(&log)), "it crashed: uncaught");
    }

    #[test]
    fn a_runs_end_is_told_from_its_log_in_either_apps_form() {
        let android = |level: &str, msg: &str| format!("14:03:07.250 {level} runs: {msg}");
        let desktop = |level: &str, msg: &str| format!("[2026-11-29T14:03:07Z {level:<5} tooncraft_desktop] {msg}");
        for form in [&android as &dyn Fn(&str, &str) -> String, &desktop] {
            let log =
                |lines: &[(&str, &str)]| lines.iter().map(|(l, m)| form(l, m)).collect::<Vec<_>>().join("\n") + "\n";
            assert_eq!(run_end(Some(&log(&[("INFO", "opened"), ("INFO", CLOSED)]))), "it closed as it should");
            // a panic, its message's first line told, the lines under it not
            let panicked =
                log(&[("INFO", "opened"), ("ERROR", "panic: index out of bounds at x.rs:3:9")]) + "  0: a frame\n";
            assert_eq!(run_end(Some(&panicked)), "it crashed: index out of bounds at x.rs:3:9");
            // the interface's crash, after which the app never closed
            let crashed =
                log(&[("ERROR", "the app crashed: uncaught on thread \"main\": java.lang.IllegalStateException: no")]);
            assert_eq!(
                run_end(Some(&crashed)),
                "it crashed: uncaught on thread \"main\": java.lang.IllegalStateException: no"
            );
            // a panic on a thread, then a close as it should
            let both = log(&[("ERROR", "panic: a worker"), ("INFO", CLOSED)]);
            assert_eq!(
                run_end(Some(&both)),
                "it closed as it should, after 1 panic or crash on the way (the last: a worker)"
            );
            // neither: the log just stops; a "panic: " that isn't an error's message is nothing
            let stops = log(&[("INFO", "frame"), ("WARN", "panic: not one")]);
            assert!(run_end(Some(&stops)).starts_with("its log stops without the app closing"), "{stops}");
            // a close the app opened again after isn't the run's end
            let again = log(&[("INFO", CLOSED), ("INFO", REOPENED), ("INFO", "frame")]);
            assert!(run_end(Some(&again)).starts_with("its log stops"), "{again}");
            // the close is the line's whole message, not words in another
            assert!(run_end(Some(&log(&[("INFO", "the app closed its menu")]))).starts_with("its log stops"));
        }
        // a panic as the hooks write it: where on its first line, what on the next
        let hook = "[2026-11-29T14:03:07Z ERROR tooncraft_desktop] panic: panicked at desktop/src/ui.rs:10:5:\n\
                    index out of bounds: the len is 0\n";
        assert_eq!(
            run_end(Some(hook)),
            "it crashed: panicked at desktop/src/ui.rs:10:5: index out of bounds: the len is 0"
        );
        assert_eq!(run_end(None), "no log of it");
        assert_eq!(run_end(Some("\n")), "no log of it");
        // a crash's words are cut to their most
        let long = format!("14:03:07.250 ERROR crash: {CRASHED}{}", "x".repeat(1000));
        assert_eq!(run_end(Some(&long)).chars().count(), "it crashed: ".len() + SAID_MOST);
    }

    #[test]
    fn the_run_before_and_its_gpu_record_are_told_from_its_folder() {
        let dir = std::env::temp_dir().join(format!("tooncraft-runs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // nothing yet
        assert_eq!(run_before_lines(&dir), [format!("{RUN_BEFORE}no log of it")]);
        // a run whose log stops: the last things the person did in it
        std::fs::write(
            dir.join(crate::applog::PREVIOUS_LOG_FILE),
            "09:00:00.000 INFO tool: the eraser taken up\n09:00:01.000 INFO stroke: a stroke\n\
             09:00:02.000 INFO export: export started from the Video tab\n",
        )
        .unwrap();
        let lines = run_before_lines(&dir);
        assert_eq!(
            lines[1],
            format!(
                "{DONE_BEFORE}the last 2 things the person did, the oldest first:\n  09:00:00.000 tool: the eraser \
                 taken up\n  09:00:02.000 export: export started from the Video tab"
            )
        );
        std::fs::write(dir.join(crate::applog::PREVIOUS_LOG_FILE), format!("09:00:00.000 INFO runs: {CLOSED}\n"))
            .unwrap();
        std::fs::write(dir.join(GPU_START_RECORD), record_text(GpuStart::Made, "Vulkan", "Adreno 750")).unwrap();
        let version = env!("TOONCRAFT_VERSION");
        assert_eq!(
            run_before_lines(&dir),
            [
                format!("{RUN_BEFORE}it closed as it should"),
                format!("{RECORD_LEFT}Vulkan made (Adreno 750), kept by ToonCraft {version}"),
            ]
        );
        assert_eq!(record_text(GpuStart::Trying, "", ""), format!("trying\nToonCraft {version}\n"));
        assert_eq!(record_text(GpuStart::Drew, "Dx12", "RTX"), format!("Dx12 drew (RTX)\nToonCraft {version}\n"));
        assert_eq!(record_shown("trying"), Some("trying".to_owned()));
        assert_eq!(record_shown(" \n"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_systems_word_on_the_last_runs_is_told_newest_first_with_a_trace_cut_to_its_most() {
        let anr = RunExit {
            at_ms: 1_795_960_987_250,
            reason: 6,
            status: 0,
            importance: 100,
            pss_kb: 812 << 10,
            rss_kb: 1020 << 10,
            description: "user request after error: Input dispatching timed out".into(),
            trace: Some("\"main\" prio=5 tid=1 Native\n  at a.b(c.kt:1)\n".into()),
        };
        let older = RunExit { at_ms: 1_795_900_000_000, reason: 3, importance: 400, ..RunExit::default() };
        let lines = last_runs_lines(vec![older.clone(), anr]);
        assert_eq!(
            lines,
            [
                format!(
                    "{SYSTEM_SAYS}2026-11-29 14:03:07.250 UTC, it stopped answering (ANR) (reason 6, status 0), in \
                     front (importance 100), holding 812 MB (1020 MB resident): user request after error: Input \
                     dispatching timed out\n    \"main\" prio=5 tid=1 Native\n      at a.b(c.kt:1)"
                ),
                "the system says an earlier run ended: 2026-11-28 21:06:40.000 UTC, the system ended it, short of \
                 memory (reason 3, status 0), in the background (importance 400), holding 0 MB (0 MB resident)"
                    .to_owned(),
            ]
        );
        assert_eq!(last_runs_lines(Vec::new()), ["the system knows of no run before"]);
        // a native crash names the signal that ended it
        let native = RunExit { reason: 5, status: 11, description: String::new(), trace: None, ..older.clone() };
        let said = &last_runs_lines(vec![native])[0];
        assert!(said.contains("(reason 5, status 11, SIGSEGV, a bad memory access)"), "{said}");
        let killed = RunExit { reason: 2, status: 9, description: String::new(), trace: None, ..older.clone() };
        assert!(last_runs_lines(vec![killed])[0].contains("(reason 2, status 9, SIGKILL, killed)"));
        // a long trace: its start, to a line's end, and how much more there was
        let long = RunExit { trace: Some("a line of a trace\n".repeat(10_000)), ..older };
        let line = &last_runs_lines(vec![long])[0];
        assert!(line.len() < TRACE_MOST + 2_000, "{}", line.len());
        assert!(line.ends_with("KB more of it left out ...]"), "{}", &line[line.len() - 80..]);
        assert!(line.contains("\n    a line of a trace\n"));
        assert_eq!(reason_words(99), "a reason this version doesn't know");
    }

    /// A device made the usual way that never drew before the run ended (on one GPU the canvas
    /// stayed black and the app crashed in its driver as the project was left, run after run):
    /// the next run draws with OpenGL ES, and keeps to it while it draws, until another version.
    #[test]
    fn a_usual_device_that_never_drew_has_the_next_run_draw_with_opengl_es() {
        let v = "0.0.1-beta";
        let left = |stage: GpuStart, backend: &str| {
            record_text(stage, backend, "PowerVR Rogue GE8320").replace(env!("TOONCRAFT_VERSION"), v)
        };
        assert_eq!(gl_first_after(&left(GpuStart::Made, "Vulkan"), v), Some(GlFirst::NeverDrew));
        assert_eq!(gl_first_after(&left(GpuStart::Drew, "Gl"), v), Some(GlFirst::DrewWithGl));
        assert_eq!(gl_first_after(&left(GpuStart::Drew, "Vulkan"), v), None);
        assert_eq!(gl_first_after(&left(GpuStart::Made, "Gl"), v), None);
        assert_eq!(gl_first_after(&left(GpuStart::Trying, ""), v), None);
        // another version's record: the usual way again
        assert_eq!(gl_first_after(&left(GpuStart::Made, "Vulkan"), "0.0.2"), None);
        assert_eq!(gl_first_after("", v), None);
        assert_eq!(gl_first_after("Vulkan made (PowerVR Rogue GE8320)\n", v), None);
        // each reason says why in the log, and that the canvas is drawn with OpenGL ES
        for why in [GlFirst::NeverDrew, GlFirst::DrewWithGl, GlFirst::CrashedOnUsual] {
            assert!(why.told().contains("with OpenGL ES"), "{why:?}");
        }
    }

    /// A phone's driver crashed the app in native code 8 s after a project opened, its canvas made
    /// the usual way; the run after it made no canvas and the system ended it short of memory
    /// in the background. The next runs draw with OpenGL ES, whether the device drew first or not;
    /// a crash in the background, after a run that ended otherwise, or with OpenGL ES doesn't.
    #[test]
    fn a_native_crash_in_front_with_the_canvas_on_the_usual_way_has_the_next_runs_draw_with_opengl_es() {
        let v = "0.0.1-beta-nightly.20261205.1";
        let left = |stage: GpuStart, backend: &str| {
            record_text(stage, backend, "PowerVR Rogue GE8320").replace(env!("TOONCRAFT_VERSION"), v)
        };
        let written = 1_764_955_548_700; // 17:25:48.700
        let exit = |at_ms: i64, reason: i32, importance: i32| RunExit {
            at_ms,
            reason,
            status: if reason == 5 { 11 } else { 0 },
            importance,
            ..RunExit::default()
        };
        let crash = exit(written + 8_288, 5, 100);
        let killed_after = exit(written + 18_131, 3, 400);
        let older_crash = exit(written - 60_000, 5, 100);
        let runs = vec![killed_after.clone(), crash, older_crash.clone()];
        let made = left(GpuStart::Made, "Vulkan");
        assert!(crashed_on_usual(&made, written, v, &runs));
        // it drew, then its driver crashed on a later frame
        assert!(crashed_on_usual(&left(GpuStart::Drew, "Vulkan"), written, v, &runs));
        // the run that made the device ended otherwise (a crash after it came from a run with none)
        assert!(!crashed_on_usual(&made, written, v, &[killed_after.clone(), exit(written + 30_000, 5, 100)]));
        // in the background, or a run before the record was written
        assert!(!crashed_on_usual(&made, written, v, &[exit(written + 8_288, 5, 400)]));
        assert!(!crashed_on_usual(&made, written, v, &[older_crash]));
        // with OpenGL ES, still starting, another version's, or nothing the system says
        assert!(!crashed_on_usual(&left(GpuStart::Drew, "Gl"), written, v, &runs));
        assert!(!crashed_on_usual(&left(GpuStart::Made, "Gl"), written, v, &runs));
        assert!(!crashed_on_usual(&left(GpuStart::Trying, ""), written, v, &runs));
        assert!(!crashed_on_usual(&made, written, "0.0.2", &runs));
        assert!(!crashed_on_usual(&made, written, v, &[]));
    }
}
