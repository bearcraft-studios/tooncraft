//! Which graphics backend the desktop's window starts on. Each is tried in an order of its own
//! for the system (and, on Windows, the GPU); one whose device can't be made gives way to the next
//! at once, and one the app crashed or hung on before its first frame gives way to the next at the
//! app's next start (the app starts itself again after such a crash, and after a hang of
//! [`HANG_MS`] in a step of the start). The GPU start record in the log's folder keeps the stage
//! the latest start got to, with the build and the GPU's driver it was kept by: a new build or
//! driver starts from the first again. Once every backend has stopped a start in turn, the person
//! is told where the log to send is before they are all tried again.

use tooncraft_gpu::wgpu::{Backend, Backends, DeviceType};

/// Intel's PCI vendor number, as its GPUs give it.
pub const INTEL: u32 = 0x8086;

/// The system the desktop app runs on, as the backends' order sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// Windows on x86 (x64 or 32-bit).
    Windows,
    /// Windows on ARM: Direct3D 12 is its own drivers' way.
    WindowsArm,
    Linux,
    Mac,
}

impl System {
    /// The system this was built for.
    pub fn this() -> System {
        if cfg!(all(windows, target_arch = "aarch64")) {
            System::WindowsArm
        } else if cfg!(windows) {
            System::Windows
        } else if cfg!(target_os = "macos") {
            System::Mac
        } else {
            System::Linux
        }
    }
}

/// The order to try the backends in on `system`, drawing with `gpu` (its vendor and type, of
/// those [`picked_gpu`] picks; none if unknown). On Windows: Vulkan, then Direct3D 12, then
/// OpenGL, except on an Intel integrated GPU, whose Vulkan drivers are the ones that crash (and
/// chips before the 6th generation have none), where Direct3D 12 comes first and Vulkan last.
pub fn backend_order(system: System, gpu: Option<(u32, DeviceType)>) -> Vec<Backend> {
    match system {
        System::Windows if gpu == Some((INTEL, DeviceType::IntegratedGpu)) => {
            vec![Backend::Dx12, Backend::Gl, Backend::Vulkan]
        }
        System::Windows => vec![Backend::Vulkan, Backend::Dx12, Backend::Gl],
        System::WindowsArm => vec![Backend::Dx12, Backend::Vulkan, Backend::Gl],
        System::Linux => vec![Backend::Vulkan, Backend::Gl],
        System::Mac => vec![Backend::Metal],
    }
}

/// Of `order`, the backends this build can make (`built`, those wgpu was built with): a start never
/// tries one that isn't there.
pub fn only_built(order: Vec<Backend>, built: Backends) -> Vec<Backend> {
    order.into_iter().filter(|&b| built.contains(Backends::from(b))).collect()
}

/// The GPU the window draws with, of `gpus` (vendor and type, as listed): the first discrete one,
/// else the first integrated one, as a device made for high performance picks it; none if all are
/// software or unknown.
pub fn picked_gpu(gpus: &[(u32, DeviceType)]) -> Option<(u32, DeviceType)> {
    let first = |kind| gpus.iter().copied().find(|&(_, t)| t == kind);
    first(DeviceType::DiscreteGpu).or_else(|| first(DeviceType::IntegratedGpu))
}

/// How far a backend got in the window's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Its device being made.
    Trying,
    /// Its device made, no frame shown yet.
    Made,
    /// A frame drawn and shown with it.
    Drew,
}

/// The key a record is kept with: the version, the build (`build`: one number for each app file,
/// as a nightly keeps the version of the release before) and the GPU's driver (`driver`).
pub fn record_key(version: &str, build: &str, driver: &str) -> String {
    format!("ToonCraft {version} (desktop), build {build}, driver {driver}")
}

/// The record's text: `backend` got to `stage` (on the GPU `name`), kept with `key` (see
/// [`record_key`]).
pub fn record_text(stage: Stage, backend: Backend, name: &str, key: &str) -> String {
    let stage = match stage {
        Stage::Trying => format!("{backend:?} trying"),
        Stage::Made => format!("{backend:?} made ({name})"),
        Stage::Drew => format!("{backend:?} drew ({name})"),
    };
    format!("{stage}\n{key}\n")
}

/// A record's backend and stage, if it is one of [`record_text`]'s kept with `key`.
fn read_record<'a>(text: &'a str, key: &str) -> Option<(&'a str, Stage)> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (stage, kept) = (lines.next()?, lines.next()?);
    if kept != key {
        return None;
    }
    let (backend, rest) = stage.split_once(' ')?;
    let stage = if rest == "trying" {
        Stage::Trying
    } else if rest.starts_with("made (") {
        Stage::Made
    } else if rest.starts_with("drew (") {
        Stage::Drew
    } else {
        return None;
    };
    Some((backend, stage))
}

/// Where a start begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// From the backend at this index of the order; with what to tell the log, if anything.
    At(usize, Option<String>),
    /// Every backend in the order stopped a start before its first frame, one start after another
    /// (the last of them the one before this): the person is told where the log to send is, then
    /// each gets another try from the first; with what to tell the log.
    AllStopped(String),
    /// Every backend was tried and failed: none is tried again in this start.
    NoneLeft,
}

/// How long one step of the window's start (a backend's device being made, or its first frame
/// drawn) may keep the window's thread before the start is taken for hung: the app then starts
/// again on the next backend, as after a crash. Far past what a slow computer takes (a second or
/// two), and past the five seconds after which the system greys the window out as not
/// answering.
pub const HANG_MS: u64 = 20_000;

/// Whether a step of the start that began at `began` (ms on a clock of the app's, 0: none under
/// way) has kept the window's thread past `bound` ms at `now`: hung.
pub fn hung(began: u64, now: u64, bound: u64) -> bool {
    began != 0 && now.saturating_sub(began) > bound
}

/// The log's words for a start that hung on `backend` (`made`: its device made, its first frame
/// not yet shown) for `secs` seconds.
pub fn hang_words(backend: Backend, made: bool, secs: u64) -> String {
    let step = if made { "drawing its first frame" } else { "making its device" };
    format!(
        "the start hung on {backend:?} for {secs} s ({step}) before the window's first frame: started again on \
         the next graphics backend"
    )
}

/// The file kept beside the logs as the GPUs are listed at the start (on Windows, before the
/// window opens: listing them loads each one's driver): the build listing them, and whether its
/// listing ended.
pub const GPU_LIST_RECORD: &str = "gpu-list.txt";

/// What the listing's record says while build `build` lists the GPUs.
pub fn listing_text(build: &str) -> String {
    format!("listing {build}\n")
}

/// What the listing's record says once build `build` has listed the GPUs.
pub fn listed_text(build: &str) -> String {
    format!("listed {build}\n")
}

/// Whether build `build` lists the GPUs as it starts, the listing's record saying `record`: not
/// when a start of the same build stopped as it listed them (it crashed or hung in a driver, as
/// each of its starts would); a build of another version or file tries again.
pub fn list_gpus(record: &str, build: &str) -> bool {
    record != listing_text(build)
}

/// The log's words for a start that hung for `secs` seconds listing the GPUs.
pub fn list_hang_words(secs: u64) -> String {
    format!(
        "the start hung for {secs} s listing the GPUs (loading their drivers) before the window opened: started \
         again without listing them"
    )
}

/// Where this start begins, of `order`: after `tried` backends when the app started itself again
/// as one crashed or hung; else after the backend the record (`record`, kept with `key`) says the
/// app crashed or hung on before its first frame; else on the one that drew; else from the first.
/// A record of another build or driver starts from the first again. One that says the last in the
/// order stopped (each having stopped a start in turn) tells the person where the log is, then
/// gives them all another chance.
pub fn start_at(record: &str, key: &str, order: &[Backend], tried: Option<usize>) -> Start {
    if let Some(tried) = tried {
        return if tried < order.len() {
            Start::At(tried, Some(format!("started again after a crash: {} tried", tried)))
        } else {
            Start::NoneLeft
        };
    }
    if record.trim().is_empty() {
        return Start::At(0, None);
    }
    let Some((backend, stage)) = read_record(record, key) else {
        return Start::At(
            0,
            Some("the GPU start record was kept by another build or driver: from the first".to_owned()),
        );
    };
    let Some(at) = order.iter().position(|b| format!("{b:?}") == backend) else {
        return Start::At(0, None);
    };
    match (stage, order.get(at + 1)) {
        (Stage::Drew, _) => Start::At(at, None),
        (_, Some(next)) => Start::At(
            at + 1,
            Some(format!(
                "the last start stopped on {backend} before its first frame (a crash or a hang): {next:?} first"
            )),
        ),
        (_, None) => Start::AllStopped(format!(
            "the last start stopped on {backend}, the last backend: the person told where the log is, then every \
             one gets another try"
        )),
    }
}

/// Why a backend didn't start the window (see [`start_window`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The GPU it would draw with is the system's software renderer, named (Direct3D 12's WARP,
    /// Mesa's llvmpipe or lavapipe, SwiftShader): it draws on the processor, many times slower than
    /// any GPU. A GPU its backend leaves out (wgpu's Direct3D 12 leaves out Intel's 4th-generation
    /// HD Graphics) leaves the software renderer alone on it.
    Software(String),
    /// It couldn't start, and why.
    Failed(String),
}

/// Whether a window's device is made on a GPU of `kind`: a software renderer only when
/// `software_too` (no backend in the order had a GPU).
pub fn takes_gpu(kind: DeviceType, software_too: bool) -> bool {
    software_too || kind != DeviceType::Cpu
}

/// The window started on the first backend of `order` (from `first` on) that `start` starts it
/// with: `start` is given each one's index and whether it may draw on a software renderer. A
/// backend that offers only the software renderer is passed over while the backends after it are
/// tried for a GPU, and started on the software renderer only once none has one. Why each failed,
/// if none started.
pub fn start_window<T>(
    order: &[Backend],
    first: usize,
    mut start: impl FnMut(usize, Backend, bool) -> Result<T, Refused>,
) -> Result<T, Vec<String>> {
    let mut failed = Vec::new();
    let mut software = Vec::new();
    for (index, backend) in order.iter().copied().enumerate().skip(first) {
        match start(index, backend, false) {
            Ok(started) => return Ok(started),
            Err(Refused::Software(name)) => {
                log::warn!(
                    "graphics backend {backend:?} has only the software renderer ({name}): a GPU looked for on the \
                     next backends first"
                );
                software.push((index, backend, name));
            }
            Err(Refused::Failed(why)) => failed.push(format!("{backend:?}: {why}")),
        }
    }
    for (index, backend, name) in software {
        log::warn!(
            "no graphics backend has a GPU it can draw with: the window drawn on the software renderer ({name}, \
             {backend:?}), many times slower"
        );
        match start(index, backend, true) {
            Ok(started) => return Ok(started),
            Err(Refused::Software(why) | Refused::Failed(why)) => failed.push(format!("{backend:?}: {why}")),
        }
    }
    Err(failed)
}

/// The message shown when no backend could start the window, with why (`why`) and the full path of
/// the log to send (`log`); it ends asking whether to open the log's folder (its box's Yes or No).
pub fn no_gpu_text(why: &str, log: &str) -> String {
    format!(
        "ToonCraft couldn't start its graphics on this computer ({why}).\n\nUpdating the graphics driver may \
         help. Please send this log file with your report:\n\n{log}\n\nOpen the folder it's in?"
    )
}

/// The message shown when each backend has stopped a start in turn ([`Start::AllStopped`]), with
/// the full path of the log to send (`log`); it ends asking whether to open the log's folder (its
/// box's Yes or No). The app then tries them all again.
pub fn all_stopped_text(log: &str) -> String {
    format!(
        "ToonCraft stopped before it could show its window, each time it started, with each of the ways it \
         has to draw on this computer.\n\nUpdating the graphics driver may help. Please send this log file with \
         your report:\n\n{log}\n\nToonCraft tries them all again now. Open the folder the log is in?"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ToonCraft 0.0.9 (desktop), build 123-456, driver 31.0.101.5382";

    fn left(stage: Stage, backend: Backend) -> String {
        record_text(stage, backend, "Intel(R) UHD Graphics 620", KEY)
    }

    #[test]
    fn windows_tries_vulkan_then_dx12_then_gl() {
        let nvidia = Some((0x10de, DeviceType::DiscreteGpu));
        assert_eq!(backend_order(System::Windows, nvidia), [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
        assert_eq!(backend_order(System::Windows, None), [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
        // Intel's discrete Arc keeps the order
        let arc = Some((INTEL, DeviceType::DiscreteGpu));
        assert_eq!(backend_order(System::Windows, arc), [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
    }

    #[test]
    fn intel_integrated_starts_on_dx12_and_tries_vulkan_last() {
        let intel = Some((INTEL, DeviceType::IntegratedGpu));
        assert_eq!(backend_order(System::Windows, intel), [Backend::Dx12, Backend::Gl, Backend::Vulkan]);
        assert_eq!(backend_order(System::WindowsArm, None), [Backend::Dx12, Backend::Vulkan, Backend::Gl]);
        assert_eq!(backend_order(System::Linux, intel), [Backend::Vulkan, Backend::Gl]);
        assert_eq!(backend_order(System::Mac, None), [Backend::Metal]);
    }

    #[test]
    fn a_backend_the_build_lacks_is_left_out_of_the_order() {
        let order = backend_order(System::Windows, None);
        assert_eq!(only_built(order.clone(), Backends::VULKAN | Backends::DX12), [Backend::Vulkan, Backend::Dx12]);
        let intel = backend_order(System::Windows, Some((INTEL, DeviceType::IntegratedGpu)));
        assert_eq!(only_built(intel, Backends::DX12 | Backends::GL), [Backend::Dx12, Backend::Gl]);
        assert_eq!(only_built(order.clone(), Backends::all()), order);
        assert!(only_built(order, Backends::empty()).is_empty());
    }

    #[test]
    fn the_gpu_picked_is_the_first_discrete_else_integrated() {
        use DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
        let laptop = [(INTEL, IntegratedGpu), (0x10de, DiscreteGpu), (0x1414, Cpu)];
        assert_eq!(picked_gpu(&laptop), Some((0x10de, DiscreteGpu)));
        assert_eq!(picked_gpu(&[(0x1414, Cpu), (INTEL, IntegratedGpu)]), Some((INTEL, IntegratedGpu)));
        assert_eq!(picked_gpu(&[(0x1414, Cpu)]), None);
        assert_eq!(picked_gpu(&[]), None);
    }

    #[test]
    fn records_read_back_with_their_key_only() {
        assert_eq!(read_record(&left(Stage::Trying, Backend::Vulkan), KEY), Some(("Vulkan", Stage::Trying)));
        assert_eq!(read_record(&left(Stage::Made, Backend::Dx12), KEY), Some(("Dx12", Stage::Made)));
        assert_eq!(read_record(&left(Stage::Drew, Backend::Gl), KEY), Some(("Gl", Stage::Drew)));
        assert_eq!(record_text(Stage::Made, Backend::Dx12, "A", "k"), "Dx12 made (A)\nk\n");
        // another build, another driver, the tablet's record, a record cut short, nothing
        let other = record_key("0.0.9", "123-457", "31.0.101.5382");
        assert_eq!(read_record(&left(Stage::Drew, Backend::Gl), &other), None);
        assert_eq!(read_record(&left(Stage::Drew, Backend::Gl), &record_key("0.0.9", "123-456", "32.0")), None);
        assert_eq!(read_record("Vulkan made (Adreno 750)\nToonCraft 0.0.9\n", KEY), None);
        assert_eq!(read_record("Vulkan tr", KEY), None);
        assert_eq!(read_record(&format!("Vulkan dancing\n{KEY}\n"), KEY), None);
        assert_eq!(read_record("", KEY), None);
        // (Windows' line ends read the same)
        assert_eq!(read_record(&format!("Dx12 drew (A)\r\n{KEY}\r\n"), KEY), Some(("Dx12", Stage::Drew)));
    }

    #[test]
    fn a_start_that_crashed_or_hung_moves_on_to_the_next() {
        let order = backend_order(System::Windows, None);
        let at = |record: &str| match start_at(record, KEY, &order, None) {
            Start::At(i, _) => Some(i),
            // (told first, then from the first)
            Start::AllStopped(_) => Some(0),
            Start::NoneLeft => None,
        };
        // nothing kept: the first
        assert_eq!(at(""), Some(0));
        // a crash or hang as Vulkan's device was made, or after it before the first frame
        assert_eq!(at(&left(Stage::Trying, Backend::Vulkan)), Some(1));
        assert_eq!(at(&left(Stage::Made, Backend::Vulkan)), Some(1));
        assert_eq!(at(&left(Stage::Made, Backend::Dx12)), Some(2));
        // one that drew is kept
        assert_eq!(at(&left(Stage::Drew, Backend::Dx12)), Some(1));
        assert_eq!(at(&left(Stage::Drew, Backend::Gl)), Some(2));
        // the last failed: the person told, then all of them again from the first
        assert!(matches!(start_at(&left(Stage::Made, Backend::Gl), KEY, &order, None), Start::AllStopped(_)));
        assert!(matches!(start_at(&left(Stage::Trying, Backend::Gl), KEY, &order, None), Start::AllStopped(_)));
        assert_eq!(at(&left(Stage::Made, Backend::Gl)), Some(0));
        // a new build or driver: from the first, even after one that drew
        let other = record_text(Stage::Drew, Backend::Gl, "A", &record_key("0.0.10", "1-2", "31.0.101.5382"));
        assert_eq!(at(&other), Some(0));
        // a backend not in this order (Metal's record carried over): the first
        assert_eq!(at(&left(Stage::Drew, Backend::Metal)), Some(0));
        // on an Intel integrated GPU a Vulkan that crashed is the last: from the first again
        let intel = backend_order(System::Windows, Some((INTEL, DeviceType::IntegratedGpu)));
        assert_eq!(
            start_at(&left(Stage::Made, Backend::Vulkan), KEY, &intel, None),
            Start::AllStopped(
                "the last start stopped on Vulkan, the last backend: the person told where the log is, then every \
                 one gets another try"
                    .to_owned()
            )
        );
        assert!(matches!(start_at(&left(Stage::Made, Backend::Dx12), KEY, &intel, None), Start::At(1, Some(_))));
    }

    #[test]
    fn a_start_again_after_a_crash_goes_on_from_where_it_was() {
        let order = backend_order(System::Windows, None);
        // (the record is not read then: the crash's start says how far it got)
        let drew = left(Stage::Drew, Backend::Vulkan);
        assert!(matches!(start_at(&drew, KEY, &order, Some(1)), Start::At(1, Some(_))));
        assert!(matches!(start_at("", KEY, &order, Some(2)), Start::At(2, Some(_))));
        assert_eq!(start_at("", KEY, &order, Some(3)), Start::NoneLeft);
        assert_eq!(start_at("", KEY, &order, Some(9)), Start::NoneLeft);
    }

    #[test]
    fn the_message_names_the_log_to_send_and_offers_its_folder() {
        let log = "C:\\Users\\a\\AppData\\Roaming\\ToonCraft\\tooncraft-log.txt";
        let text = no_gpu_text("no GPU", log);
        assert!(text.starts_with("ToonCraft couldn't start its graphics on this computer (no GPU).\n\n"), "{text}");
        assert!(text.contains("Please send this log file with your report:"), "{text}");
        // the full path on a line of its own, then the question the box's Yes and No answer
        assert!(text.ends_with(&format!("\n\n{log}\n\nOpen the folder it's in?")), "{text}");
        // each backend stopped a start in turn: the same log named, the app going on to try again
        let text = all_stopped_text(log);
        assert!(text.contains("Please send this log file with your report:"), "{text}");
        assert!(
            text.ends_with(&format!("\n\n{log}\n\nToonCraft tries them all again now. Open the folder the log is in?"))
        );
    }

    /// A step of the start is hung only once it has kept the window's thread past the bound; none
    /// under way (0) never is, and a clock read before the step began counts as no time.
    #[test]
    fn a_start_that_stopped_listing_the_gpus_lists_none_until_another_build() {
        let build = "1.2.3 9001-1765000000";
        assert!(list_gpus("", build), "no record: the first start");
        assert!(list_gpus(&listed_text(build), build), "listed the last time");
        assert!(!list_gpus(&listing_text(build), build), "stopped listing them the last time");
        assert!(list_gpus(&listing_text("1.2.3 9002-1765000100"), build), "another build tries again");
        assert!(list_gpus("listing 1.2.3 9001-", build), "a record cut short says nothing");
        assert_eq!(listing_text(build), "listing 1.2.3 9001-1765000000\n");
        assert_eq!(
            list_hang_words(20),
            "the start hung for 20 s listing the GPUs (loading their drivers) before the window opened: started \
             again without listing them"
        );
    }

    #[test]
    fn a_step_of_the_start_is_hung_past_the_bound_only() {
        assert!(!hung(0, u64::MAX, HANG_MS), "no step under way");
        assert!(!hung(1_000, 1_000 + HANG_MS, HANG_MS), "at the bound");
        assert!(hung(1_000, 1_001 + HANG_MS, HANG_MS));
        assert!(!hung(5_000, 4_000, HANG_MS), "a clock read before the step");
        // the bound: past the system's five seconds and many times a slow computer's start
        assert!((10_000..=30_000).contains(&HANG_MS));
        assert_eq!(
            hang_words(Backend::Vulkan, false, 20),
            "the start hung on Vulkan for 20 s (making its device) before the window's first frame: started again \
             on the next graphics backend"
        );
        assert!(hang_words(Backend::Dx12, true, 21).contains("Dx12 for 21 s (drawing its first frame)"));
    }

    /// What a start drew with (the backend and the GPU's name), or why each failed; and the tries.
    type Started = (Result<(Backend, String), Vec<String>>, Vec<(usize, bool)>);

    /// A PC whose backends offer these GPUs (none: the backend can't start), started as the
    /// window's start does: the backend it drew with and the software renderer's name if it drew on
    /// it, and the tries in order (index, whether software was taken).
    fn started_on(order: &[Backend], offers: &[(Backend, Option<(&str, DeviceType)>)]) -> Started {
        let mut tries = Vec::new();
        let started = start_window(order, 0, |index, backend, software_too| {
            tries.push((index, software_too));
            let offered = offers.iter().find(|(b, _)| *b == backend).and_then(|(_, gpu)| *gpu);
            let Some((name, kind)) = offered else { return Err(Refused::Failed("no GPU".to_owned())) };
            if !takes_gpu(kind, software_too) {
                return Err(Refused::Software(name.to_owned()));
            }
            Ok((backend, name.to_owned()))
        });
        (started, tries)
    }

    /// An Intel HD Graphics 4400 PC (GitHub #86): wgpu's Direct3D 12 leaves the 4th-generation HD
    /// Graphics out, so the GPU listing finds none (the order for an unknown GPU), Vulkan has no
    /// driver for it, and Direct3D 12 offers only WARP, the software renderer: the window starts on
    /// OpenGL, its GPU. It drew on WARP before, every frame on the processor.
    #[test]
    fn a_pc_whose_gpu_direct3d_leaves_out_draws_on_opengl_not_the_software_renderer() {
        use DeviceType::{Cpu, IntegratedGpu};
        let order = backend_order(System::Windows, picked_gpu(&[(0x1414, Cpu)]));
        assert_eq!(order, [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
        let haswell = [
            (Backend::Vulkan, None),
            (Backend::Dx12, Some(("Microsoft Basic Render Driver", Cpu))),
            (Backend::Gl, Some(("Intel(R) HD Graphics 4400", IntegratedGpu))),
        ];
        let (started, tries) = started_on(&order, &haswell);
        assert_eq!(started, Ok((Backend::Gl, "Intel(R) HD Graphics 4400".to_owned())));
        assert_eq!(tries, [(0, false), (1, false), (2, false)]);
    }

    /// With no GPU on any backend (a virtual machine, a remote desktop) the software renderer still
    /// draws: tried last, after every backend was asked for a GPU. A GPU first in the order is taken
    /// at once, as before.
    #[test]
    fn the_software_renderer_draws_only_when_no_backend_has_a_gpu() {
        use DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
        let order = [Backend::Vulkan, Backend::Dx12, Backend::Gl];
        let no_gpu = [
            (Backend::Vulkan, None),
            (Backend::Dx12, Some(("Microsoft Basic Render Driver", Cpu))),
            (Backend::Gl, None),
        ];
        let (started, tries) = started_on(&order, &no_gpu);
        assert_eq!(started, Ok((Backend::Dx12, "Microsoft Basic Render Driver".to_owned())));
        assert_eq!(tries, [(0, false), (1, false), (2, false), (1, true)]);
        // Linux with Mesa's lavapipe on Vulkan and its GPU on OpenGL: the GPU
        let linux = [
            (Backend::Vulkan, Some(("llvmpipe (LLVM 17.0.6, 256 bits)", Cpu))),
            (Backend::Gl, Some(("AMD", IntegratedGpu))),
        ];
        let (started, _) = started_on(&[Backend::Vulkan, Backend::Gl], &linux);
        assert_eq!(started, Ok((Backend::Gl, "AMD".to_owned())));
        let nvidia = [(Backend::Vulkan, Some(("NVIDIA GeForce RTX 5060", DiscreteGpu)))];
        let (started, tries) = started_on(&order, &nvidia);
        assert_eq!(started, Ok((Backend::Vulkan, "NVIDIA GeForce RTX 5060".to_owned())));
        assert_eq!(tries, [(0, false)]);
        // none at all: why each failed, the software renderer's own failure among them
        let (started, _) = started_on(&order, &[]);
        assert_eq!(
            started.map(|_| ()),
            Err(vec!["Vulkan: no GPU".to_owned(), "Dx12: no GPU".to_owned(), "Gl: no GPU".to_owned()])
        );
        assert!(takes_gpu(Cpu, true) && !takes_gpu(Cpu, false) && takes_gpu(IntegratedGpu, false));
    }
}
