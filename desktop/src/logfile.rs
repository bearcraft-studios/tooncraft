//! The app's log, kept in a file beside the projects as well as on the console (which a release
//! build on Windows hasn't got): `tooncraft.log` for this run, `tooncraft.previous.log` for the
//! one before, so what happened before a crash is still there when the app is started again. A
//! panic is written to it before the app goes, and so is a crash in native code (see
//! [`crate::crash`]).
//!
//! The log opens with the computer's summary ([`device_facts`]: the app's build, the system, the
//! processor, the memory and the screen). Help's Share Log saves both runs' logs as one text file
//! where the person picks and shows it in its folder ([`share`]); the core makes the file.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tooncraft_core::applog::{self, DeviceFacts};

/// This run's log file (the run before's kept beside it), started afresh. None if it can't be
/// made (the log then goes to the console only).
pub fn open(path: &Path) -> Option<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok()?;
    }
    if path.exists() {
        let _ = std::fs::rename(path, previous(path));
    }
    File::create(path).ok()
}

/// Where the run before's log is kept.
pub fn previous(path: &Path) -> PathBuf {
    path.with_extension("previous.log")
}

/// The console and the file, each line to both.
struct Both(Option<Mutex<File>>);

impl Write for Both {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(Ok(mut f)) = self.0.as_ref().map(Mutex::lock) {
            let _ = f.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        if let Some(Ok(mut f)) = self.0.as_ref().map(Mutex::lock) {
            let _ = f.flush();
        }
        Ok(())
    }
}

/// Starts the log (Info and up unless `RUST_LOG` says otherwise) to the console and `path`, and
/// writes any panic or native crash to it.
pub fn start(path: &Path) {
    let file = open(path);
    let made = file.is_some();
    if let Some(f) = &file {
        crate::crash::watch(f);
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .target(env_logger::Target::Pipe(Box::new(Both(file.map(Mutex::new)))))
        .init();
    if !made {
        log::warn!("the log file {} couldn't be made", path.display());
    }
    // the free space where the log (and the projects) are, at the start and as a save fails
    applog::set_free_space(free_space);
    if let Some(dir) = path.parent() {
        applog::tell_free_space(dir, "at the start");
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // (wgpu's panic on a lost GPU device, caught, told as a warning: not a crash)
        let (level, text) = applog::panic_told(info);
        log::log!(level, "{text}");
        log::logger().flush();
        if level == log::Level::Error {
            // one on the window's thread before its first frame ends the app: started again on the next
            // graphics backend
            if std::thread::current().name() == Some("main") {
                crate::gpu_start::crashed();
            }
            before(info);
        }
    }));
}

/// The bytes free (to this user) and in all on the disk holding `dir`; none if the system doesn't
/// say.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn free_space(dir: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: a path ending in a nul, and two numbers to fill
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::PCWSTR(wide.as_ptr()),
            Some(&mut free),
            Some(&mut total),
            None,
        )
    }
    .ok()?;
    Some((free, total))
}

/// The bytes free (to this user) and in all on the disk holding `dir`; none if the system doesn't
/// say.
#[cfg(unix)]
#[allow(unsafe_code, clippy::unnecessary_cast)]
pub fn free_space(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is a valid one to fill; the path ends in a nul
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    // (the fields' widths differ from system to system)
    let block = (stat.f_frsize as u64).max(1);
    Some(((stat.f_bavail as u64).saturating_mul(block), (stat.f_blocks as u64).saturating_mul(block)))
}

/// The free space where no way to find it is known.
#[cfg(not(any(windows, unix)))]
pub fn free_space(_dir: &Path) -> Option<(u64, u64)> {
    None
}

/// Help's Share Log: the log to share (see the core's `applog::share`) saved where the person picks
/// in the save dialog (`tooncraft-log.txt` in the Downloads folder to begin with), from the logs in
/// `dir`, then shown in its folder to send on. Where it went; none if the dialog was cancelled;
/// what to say if it couldn't be saved.
pub fn share(dir: &Path) -> Result<Option<PathBuf>, String> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let picked = rfd::FileDialog::new()
        .set_title(tooncraft_core::projects::SHARE_LOG)
        .set_directory(share_folder(dir, home.as_deref()))
        .set_file_name(applog::SHARED_LOG_FILE)
        .add_filter("Text", &["txt"])
        .save_file();
    let Some(to) = picked else { return Ok(None) };
    save_shared(dir, &to)?;
    log::info!("the log to share saved");
    if let Err(e) = reveal_command(&to).spawn() {
        log::warn!("showing the log to share in its folder: {e}");
    }
    Ok(Some(to))
}

/// Where the save dialog of the log to share begins: the Downloads folder in `home`, if there is
/// one, else `dir` (the logs' folder).
fn share_folder(dir: &Path, home: Option<&Path>) -> PathBuf {
    home.map(|home| home.join("Downloads")).filter(|d| d.is_dir()).unwrap_or_else(|| dir.to_path_buf())
}

/// The log to share from the logs in `dir`, saved whole at `to`; what to say if it couldn't be.
pub fn save_shared(dir: &Path, to: &Path) -> Result<(), String> {
    applog::write_shared_log(dir, to).map_err(|e| {
        log::warn!("the log to share: {e}");
        applog::share_log_failed()
    })
}

/// How the system's file manager is asked to show the file at `path`: picked out in its folder
/// (Windows, macOS), or its folder opened (elsewhere).
pub fn reveal_command(path: &Path) -> std::process::Command {
    if cfg!(windows) {
        let mut c = std::process::Command::new("explorer");
        c.arg("/select,").arg(path);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(path);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path.parent().unwrap_or(path));
        c
    }
}

/// What the computer is, for the top of the log: the app's build, the system, the processor, the
/// memory, and the screen `window` is on.
pub fn device_facts(window: &winit::window::Window) -> DeviceFacts {
    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
    let size = monitor.as_ref().map(winit::monitor::MonitorHandle::size);
    let density = monitor.as_ref().map_or_else(|| window.scale_factor(), winit::monitor::MonitorHandle::scale_factor);
    let refresh = monitor.as_ref().and_then(winit::monitor::MonitorHandle::refresh_rate_millihertz);
    let (memory_total, memory_available) = memory();
    DeviceFacts {
        version: env!("TOONCRAFT_VERSION").to_owned(),
        build: format!(
            "{}, {} {}",
            if cfg!(debug_assertions) { "debug" } else { "release" },
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        system: system_name(),
        device: String::new(),
        chip: chip_name(),
        cores: std::thread::available_parallelism().map_or(0, |n| u32::try_from(n.get()).unwrap_or(u32::MAX)),
        abis: String::new(),
        memory_total,
        memory_available,
        app_memory: None,
        memory_low: false,
        screen_width: size.map_or(0, |s| s.width),
        screen_height: size.map_or(0, |s| s.height),
        density: density as f32,
        dpi: None,
        refresh_hz: refresh.map(|mhz| mhz as f32 / 1000.0),
    }
}

/// What a command prints, trimmed; none if it can't be run, fails or prints nothing.
fn command_says(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program).args(args).output().ok()?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !said.is_empty()).then_some(said)
}

/// The value of the first `key: value` line (or `key=value`) in `text` whose key is `key`.
fn value_of(text: &str, key: &str, separator: char) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(separator)?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
    })
}

/// The system and its version: "Windows 10.0.26300", "macOS 15.1", "Ubuntu 24.04 LTS (Linux 6.8.0)".
fn system_name() -> String {
    if let Some(v) = windows_version() {
        return v;
    }
    if cfg!(target_os = "macos")
        && let Some(v) = command_says("sw_vers", &["-productVersion"])
    {
        return format!("macOS {v}");
    }
    if cfg!(target_os = "linux") {
        let name = std::fs::read_to_string("/etc/os-release").ok().and_then(|t| value_of(&t, "PRETTY_NAME", '='));
        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok().map(|k| k.trim().to_owned());
        return match (name, kernel) {
            (Some(n), Some(k)) => format!("{n} (Linux {k})"),
            (Some(n), None) => n,
            (None, Some(k)) => format!("Linux {k}"),
            (None, None) => "Linux".to_owned(),
        };
    }
    std::env::consts::OS.to_owned()
}

/// Windows' own version (the one the system says to programs without a manifest is an old one).
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_version() -> Option<String> {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    let mut info =
        OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `info` is an OSVERSIONINFOW with its size set, as the call asks; it only writes it
    let status = unsafe { RtlGetVersion(&mut info) };
    (status == 0).then(|| format!("Windows {}.{}.{}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber))
}

#[cfg(not(windows))]
fn windows_version() -> Option<String> {
    None
}

/// The processor as the system names it; empty where it doesn't.
fn chip_name() -> String {
    let named = if cfg!(windows) {
        std::env::var("PROCESSOR_IDENTIFIER").ok()
    } else if cfg!(target_os = "macos") {
        command_says("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else {
        std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|t| value_of(&t, "model name", ':').or_else(|| value_of(&t, "Hardware", ':')))
    };
    named.unwrap_or_default()
}

/// The computer's memory and what is free of it, bytes, where the system says.
pub fn memory() -> (Option<u64>, Option<u64>) {
    if cfg!(windows) {
        return windows_memory();
    }
    if cfg!(target_os = "macos") {
        return (command_says("sysctl", &["-n", "hw.memsize"]).and_then(|m| m.parse().ok()), None);
    }
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |key: &str| value_of(&text, key, ':')?.strip_suffix("kB")?.trim().parse::<u64>().ok().map(|kb| kb * 1024);
    (kb("MemTotal"), kb("MemAvailable"))
}

#[cfg(not(windows))]
fn windows_memory() -> (Option<u64>, Option<u64>) {
    (None, None)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_memory() -> (Option<u64>, Option<u64>) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a MEMORYSTATUSEX with its length set, as the call asks
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() {
        return (None, None);
    }
    (Some(status.ullTotalPhys).filter(|&b| b > 0), Some(status.ullAvailPhys))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_log_to_share_is_saved_whole_where_asked_and_shown_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("tooncraft-share-desk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("ToonCraft");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("tooncraft.previous.log"), "[2026-11-28T09:00:00Z INFO  runs] the app closed\n")
            .unwrap();
        std::fs::write(logs.join("tooncraft.log"), "[2026-11-29T14:00:00Z INFO  tooncraft_desktop] ToonCraft\n")
            .unwrap();
        // the dialog begins in the Downloads folder; beside the logs where there is none
        let home = dir.join("home");
        assert_eq!(super::share_folder(&logs, Some(&home)), logs);
        assert_eq!(super::share_folder(&logs, None), logs);
        std::fs::create_dir_all(home.join("Downloads")).unwrap();
        assert_eq!(super::share_folder(&logs, Some(&home)), home.join("Downloads"));
        // into a folder not made yet, as the dialog may name
        let to = dir.join("picked").join(tooncraft_core::applog::SHARED_LOG_FILE);
        super::save_shared(&logs, &to).unwrap();
        let text = std::fs::read_to_string(&to).unwrap();
        assert!(text.starts_with("ToonCraft's log\n\nGPU start record (gpu-start.txt): none\n"), "{text}");
        assert!(text.contains("The run before: it closed as it should\n"), "{text}");
        let this = text.find("===== This run (tooncraft.log) =====\n[2026-11-29T14:00:00Z").unwrap();
        let before = text.find("===== The run before (tooncraft.previous.log) =====\n[2026-11-28T09").unwrap();
        assert!(this < before);
        // nothing half-written beside it
        let beside: Vec<_> = std::fs::read_dir(dir.join("picked")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(beside, [std::ffi::OsString::from("tooncraft-log.txt")]);
        // a place it can't go (a file where its folder would be): the words to say, nothing written
        let blocked = dir.join("a-file");
        std::fs::write(&blocked, b"x").unwrap();
        assert_eq!(
            super::save_shared(&logs, &blocked.join("tooncraft-log.txt")),
            Err(tooncraft_core::applog::share_log_failed())
        );
        // shown in its folder: picked out on Windows and macOS, the folder opened elsewhere
        let c = super::reveal_command(&to);
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let program = c.get_program().to_string_lossy().into_owned();
        if cfg!(windows) {
            assert_eq!((program.as_str(), args), ("explorer", vec!["/select,".to_owned(), to.display().to_string()]));
        } else if cfg!(target_os = "macos") {
            assert_eq!((program.as_str(), args), ("open", vec!["-R".to_owned(), to.display().to_string()]));
        } else {
            let folder = dir.join("picked").display().to_string();
            assert_eq!((program.as_str(), args), ("xdg-open", vec![folder]));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_computers_summary_reads_the_systems_files_as_they_are_written() {
        assert_eq!(
            super::value_of("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04 LTS\"\n", "PRETTY_NAME", '='),
            Some("Ubuntu 24.04 LTS".to_owned())
        );
        assert_eq!(
            super::value_of("model name\t: AMD Ryzen 9\nflags\t: fpu", "model name", ':'),
            Some("AMD Ryzen 9".to_owned())
        );
        assert_eq!(super::value_of("MemTotal:       16314628 kB", "MemTotal", ':'), Some("16314628 kB".to_owned()));
        assert_eq!(super::value_of("x: y", "model", ':'), None);
        // this computer: a system named, some cores, its memory where the system tells it
        assert!(!super::system_name().is_empty());
        let (total, available) = super::memory();
        if cfg!(any(windows, target_os = "linux")) {
            let (t, a) = (total.unwrap(), available.unwrap());
            assert!(t > 256 << 20 && a <= t, "{t} {a}");
        }
    }

    #[test]
    fn each_run_has_its_own_log_and_keeps_the_one_before() {
        let dir = std::env::temp_dir().join(format!("tooncraft-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ToonCraft").join("tooncraft.log");
        let mut first = super::open(&path).unwrap();
        std::io::Write::write_all(&mut first, b"run one\n").unwrap();
        drop(first);
        let second = super::open(&path).unwrap();
        drop(second);
        assert_eq!(std::fs::read_to_string(super::previous(&path)).unwrap(), "run one\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        assert!(super::previous(&path).ends_with("tooncraft.previous.log"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
