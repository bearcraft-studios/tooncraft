//! The canvas's GPU device and renderer kept between its windows (Android). Each window (a project
//! opened, the app back in front) began with a device of its own: the GPU's driver loaded, the
//! device made, the renderer's pipelines built and its display checked, all before the first frame,
//! the canvas covered meanwhile (a tablet: a second or more). A device that drew in a window is
//! kept as the window goes, and the next window draws with it at once on a surface of its own.
//!
//! Kept only when made the usual way (Vulkan): OpenGL ES devices are the way out for drivers that
//! fail, and are made for each window as before. A device lost meanwhile is let go of, and so is
//! one kept while the system is short of memory.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use parking_lot::Mutex;
use tooncraft_gpu::{Gpu, Renderer, wgpu};

/// A device kept from a window that went, with its renderer (the pipelines for the window's format)
/// and whether that renderer's display was checked on it.
pub(crate) struct KeptGpu {
    pub(crate) gpu: Gpu,
    pub(crate) renderer: Renderer,
    pub(crate) checked: bool,
}

/// The device kept for the next window, if any.
#[derive(Default)]
pub(crate) struct GpuKeep(Mutex<Option<KeptGpu>>);

/// Why a device isn't kept as its window goes (see [`GpuKeep::keep`]); none: it is.
pub(crate) fn not_kept(gpu: &Gpu, drew: bool) -> Option<&'static str> {
    if gpu.watch.is_lost() {
        Some("lost")
    } else if !drew {
        Some("it never drew a frame")
    } else if gpu.adapter.get_info().backend == wgpu::Backend::Gl {
        Some("made with OpenGL ES")
    } else {
        None
    }
}

impl GpuKeep {
    /// Keeps `kept` for the next window, if its device drew a frame (`drew`) the usual way and isn't
    /// lost (else it is let go of); the renderer lets go of every picture it holds (only its
    /// pipelines kept). Whether it was kept.
    pub(crate) fn keep(&self, mut kept: KeptGpu, drew: bool) -> bool {
        if let Some(why) = not_kept(&kept.gpu, drew) {
            log::info!("the canvas's GPU device not kept for the next window: {why}");
            return false;
        }
        let freed = kept.renderer.let_go_of_pictures();
        log::info!(
            "the canvas's GPU device kept for the next window ({} MB of textures let go of, {} MB kept)",
            freed >> 20,
            kept.renderer.texture_bytes().total() >> 20
        );
        *self.0.lock() = Some(kept);
        true
    }

    /// The device kept, for a window whose device would be made with OpenGL ES alone (`gl`) or the
    /// usual way: none for OpenGL ES (one kept is let go of), and none if it was lost meanwhile.
    pub(crate) fn take(&self, gl: bool) -> Option<KeptGpu> {
        let kept = self.0.lock().take()?;
        if gl || kept.gpu.watch.is_lost() {
            log::info!(
                "the canvas's GPU device kept let go of: {}",
                if gl { "the window's is made with OpenGL ES" } else { "lost meanwhile" }
            );
            return None;
        }
        Some(kept)
    }

    /// Lets go of the device kept, if any (the system short of memory); whether there was one.
    pub(crate) fn let_go(&self) -> bool {
        let had = self.0.lock().take().is_some();
        if had {
            log::info!("the canvas's GPU device kept let go of: the system is short of memory");
        }
        had
    }
}

/// Whether the system's trim of memory at `level` (Android's `onTrimMemory` levels) lets go of the
/// device kept: short of memory in front (`RUNNING_CRITICAL`, 15) or away (`BACKGROUND`, 40, and
/// on). Merely going out of sight (`UI_HIDDEN`, 20) keeps it, for the window that comes back.
pub(crate) fn trim_lets_go(level: u32) -> bool {
    level == 15 || level >= 40
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept_on(gpu: &Gpu) -> KeptGpu {
        KeptGpu {
            gpu: gpu.clone(),
            renderer: Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm),
            checked: true,
        }
    }

    /// A device that drew in a window is taken by the next window as it was (its renderer and
    /// check with it), once; the window after makes its own unless it was kept again.
    #[test]
    fn a_device_that_drew_is_kept_for_the_next_window_once() {
        let Ok(gpu) = Gpu::headless_on(wgpu::Backends::PRIMARY) else {
            eprintln!("skipped: no GPU");
            return;
        };
        let keep = GpuKeep::default();
        assert!(keep.take(false).is_none(), "nothing kept at the start");
        assert!(keep.keep(kept_on(&gpu), true));
        let taken = keep.take(false).expect("the next window takes it");
        assert!(taken.gpu.device == gpu.device && taken.checked);
        assert!(keep.take(false).is_none(), "taken once");
        // kept again, then let go of as the system runs short of memory
        assert!(keep.keep(taken, true));
        assert!(keep.let_go());
        assert!(keep.take(false).is_none());
        assert!(!keep.let_go());
    }

    /// Not kept: a device that never drew a frame (it may be one whose driver fails), one lost; and
    /// none is taken for a window made with OpenGL ES, or once lost while kept.
    #[test]
    fn a_device_lost_or_that_never_drew_is_not_kept() {
        let Ok(gpu) = Gpu::headless_on(wgpu::Backends::PRIMARY) else {
            eprintln!("skipped: no GPU");
            return;
        };
        let keep = GpuKeep::default();
        assert!(!keep.keep(kept_on(&gpu), false), "never drew");
        assert!(keep.keep(kept_on(&gpu), true));
        assert!(keep.take(true).is_none(), "the window's way is OpenGL ES: let go of");
        assert!(keep.take(false).is_none(), "and gone");
        assert!(keep.keep(kept_on(&gpu), true));
        // (made before the loss: a lost device makes nothing)
        let late = kept_on(&gpu);
        gpu.simulate_loss();
        assert!(keep.take(false).is_none(), "lost while kept");
        assert!(!keep.keep(late, true), "lost before it was kept");
        assert_eq!(not_kept(&gpu, true), Some("lost"));
    }

    #[test]
    fn only_a_system_short_of_memory_lets_go_of_the_device_kept() {
        assert!(!trim_lets_go(5) && !trim_lets_go(10) && !trim_lets_go(20), "running low, out of sight: kept");
        assert!(trim_lets_go(15) && trim_lets_go(40) && trim_lets_go(60) && trim_lets_go(80));
    }
}
