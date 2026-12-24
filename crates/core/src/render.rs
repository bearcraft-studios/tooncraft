//! The render thread (Android): owns the window's surface and draws a frame whenever what the
//! canvas shows changes, the window's size changes, or it is told to stop; and as what comes or
//! moves on its own wants (see `idle_frames`): the selection's hatching as it drifts.
//!
//! A GPU device its driver loses (a driver reset, the GPU out of memory) draws nothing more: the
//! thread then lets go of it and of the surface and makes both again on the same window, at once
//! and then less and less often while that fails ([`tooncraft_gpu::remake_after`]); devices lost
//! again and again before their first frame are made less and less often too, and after a few
//! with OpenGL ES ([`tooncraft_gpu::remake_after_losses`]). Nothing of the project is lost with
//! it: the pictures live on the CPU and the new renderer sends them all again. A device that can't
//! be made one way is made the other (see `canvas_trouble`); when neither works, the user is told.
//!
//! The renderer keeps within budgets made from the device's memory and what is free of it, and
//! lets go of what it keeps only to draw quicker each time the system says it is short of memory.
//!
//! The thread draws only while its turn at the window is the current one (see `render_turns`): a
//! window let go of while a slow frame is made is drawn into no more, and the thread ends as soon
//! as the frame is done.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ndk::native_window::NativeWindow;
use tooncraft_gpu::{CopiedFrames, Gpu, Renderer, wgpu};

use crate::Shared;
use crate::gpu_keep::KeptGpu;
use crate::idle_frames::Idle;
use crate::render_turns::turn_over;

/// A device and the surface on the window it draws into.
struct Device {
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
}

impl Device {
    /// A new instance, surface and device on `window`: with OpenGL ES alone when `gl`, else with
    /// Vulkan alone.
    fn make(window: &NativeWindow, gl: bool) -> Result<Device, String> {
        // (the GPU start record says how far it got: a driver that takes the app down leaves it)
        crate::applog::gpu_start(crate::applog::GpuStart::Trying, None);
        // (one backend alone: an instance with both makes Vulkan's surface on the window too, which
        // takes the window from OpenGL ES's own; see canvas_trouble::way_backends)
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = crate::canvas_trouble::way_backends(gl);
        let instance = wgpu::Instance::new(desc);
        let surface =
            crate::window::create_surface(&instance, window).map_err(|e| format!("the window's surface: {e}"))?;
        // (a GPU whose usual way crashes in its driver isn't tried that way: the device is made
        // with OpenGL ES next, see canvas_trouble::make_either)
        if !gl
            && let Some(info) = Gpu::picked_for(&instance, &surface)
            && crate::canvas_trouble::usual_way_crashes(info.backend == wgpu::Backend::Vulkan, &info.name)
        {
            return Err(format!("{}: {}", info.name, crate::canvas_trouble::USUAL_WAY_CRASHES));
        }
        let gpu = Gpu::for_surface(instance, &surface)?;
        crate::applog::gpu_start(crate::applog::GpuStart::Made, Some(&gpu));
        Ok(Device { gpu, surface })
    }

    /// A surface on `window` for the device `kept` from the last window (see `gpu_keep`), with the
    /// renderer kept with it and whether its display was checked; an error if it can't draw there.
    fn on_kept(window: &NativeWindow, kept: KeptGpu) -> Result<(Device, Carried), String> {
        let KeptGpu { gpu, renderer, checked } = kept;
        let surface =
            crate::window::create_surface(&gpu.instance, window).map_err(|e| format!("the window's surface: {e}"))?;
        if !gpu.adapter.is_surface_supported(&surface) {
            tooncraft_gpu::let_go_of_surface(surface);
            return Err("its GPU doesn't draw in the window".to_owned());
        }
        log::info!("the canvas drawn on the GPU device kept from its last window ({})", gpu.adapter.get_info().name);
        Ok((Device { gpu, surface }, (renderer, checked)))
    }
}

/// A renderer carried over to a device's first frame (made for a window before), and whether its
/// display was checked on that device.
type Carried = (Renderer, bool);

/// What a frame is drawn into: its size in pixels and its format.
struct Shape {
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
}

/// Why drawing on a device ended.
enum Ended {
    /// The thread was told to stop: with the renderer, if one was made, whether its display was
    /// checked and whether the device drew a frame (to keep them for the next window).
    Stopped(Option<Box<Carried>>, bool),
    /// The device was lost (after it drew a frame or not): make another.
    Lost { drew: bool },
    /// The device can't draw (see `canvas_trouble::never_draws`), for this reason: the other way
    /// is tried, as when none could be made.
    Unusable(String),
}

pub(crate) fn run(shared: Arc<Shared>, window: NativeWindow, turn: u64) {
    // (the window came as the thread started: its first frame's line says how long it was covered)
    let came = Instant::now();
    let mut failed = 0u32;
    let mut losses = 0u32;
    // losses in a row before their devices drew a frame, and whether devices are made with OpenGL
    // ES after too many (see tooncraft_gpu::remake_after_losses)
    let mut unseen = 0u32;
    let mut gl = crate::applog::gl_first();
    // whether frames are copied into the window (see canvas_trouble::copies_frames): from then on
    // the window is the copies' while it lasts and takes no surface, so its devices are made with
    // OpenGL ES alone (Vulkan's surface would be made on the window)
    let mut copies = false;
    // the device the last window drew with, kept for this one (made the usual way: see gpu_keep)
    let mut kept = shared.gpu_keep.take(gl);
    loop {
        let reused = kept.take().and_then(|k| {
            Device::on_kept(&window, k)
                .inspect_err(|e| log::warn!("the GPU device kept can't draw in this window ({e}): another made"))
                .ok()
        });
        let (made, carried) = match reused {
            Some((device, carried)) => (Ok((device, false)), Some(carried)),
            None if copies => (Device::make(&window, true).map(|d| (d, true)), None),
            None => (crate::canvas_trouble::make_either(gl, |gl| Device::make(&window, gl)), None),
        };
        let device = match made {
            Ok((d, with_gl)) => {
                gl = with_gl;
                d
            }
            Err(e) => {
                // (told to the user after a few tries in a row: see canvas_trouble)
                shared.state.lock().canvas_watch.failed();
                failed += 1;
                let wait = tooncraft_gpu::remake_after(failed);
                // (the first tries, then about once a minute)
                if failed <= 3 || failed.is_multiple_of(12) {
                    log::error!("{e} (try {failed}; again in {} ms)", wait.as_millis());
                }
                if stopped_within(&shared, wait, turn) {
                    break;
                }
                continue;
            }
        };
        if losses > 0 {
            log::warn!("drawing again on a new GPU device after {losses} lost (tries {})", failed + 1);
        }
        failed = 0;
        let ended = draw_until_lost(&shared, &device, &window, (turn, came), gl, carried, &mut copies);
        // (exports smooth on this device only while the canvas draws on it; a newer thread's own
        // device stays)
        {
            let mut export = shared.export_gpu.lock();
            if export.as_ref().is_some_and(|e| e.device == device.gpu.device) {
                *export = None;
            }
        }
        // (the effects' blurs let go of the device with the canvas, unless a newer thread's took
        // them)
        crate::effects_gpu::gpu_work_off(turn);
        // the queue, then the surface, then the device it was configured on (on a lost device the
        // queue's work in flight holds the window's last image until the queue goes; a panic
        // letting go of the surface is caught, its swapchain let go of all the same)
        let Device { gpu, surface } = device;
        let ended = match ended {
            Ended::Stopped(carried, drew) => {
                keep_or_let_go(&shared, gpu, surface, carried.map(|c| *c), drew, copies);
                break;
            }
            other => other,
        };
        tooncraft_gpu::let_go_of_device_and_surface(gpu, surface);
        match ended {
            Ended::Stopped(..) => break,
            Ended::Unusable(why) => {
                {
                    let mut st = shared.state.lock();
                    st.canvas_watch.failed();
                    // the next device's first frame draws whatever shows
                    st.drawn = 0;
                }
                failed += 1;
                let wait = tooncraft_gpu::remake_after(failed);
                log::error!(
                    "the GPU device made {} draws nothing ({why}): made the other way next, in {} ms",
                    if gl { "with OpenGL ES" } else { "the usual way" },
                    wait.as_millis()
                );
                gl = crate::canvas_trouble::way_after_unusable(gl, copies);
                if stopped_within(&shared, wait, turn) {
                    break;
                }
            }
            Ended::Lost { drew } => {
                losses += 1;
                unseen = if drew { 0 } else { unseen + 1 };
                let (wait, with_gl) = tooncraft_gpu::remake_after_losses(unseen);
                if with_gl && !gl {
                    log::warn!(
                        "the GPU device was lost {unseen} times in a row before it drew a frame: the canvas drawn \
                         with OpenGL ES from now on"
                    );
                    gl = true;
                }
                // the new device's first frame draws whatever shows
                shared.state.lock().drawn = 0;
                if !wait.is_zero() && stopped_within(&shared, wait, turn) {
                    break;
                }
            }
        }
    }
    drop(window);
}

/// The longest the device's work in flight is waited on as its window goes, to keep the device.
const KEEP_WAIT: Duration = Duration::from_millis(500);

/// As the window goes (its thread stopped): the device `gpu` kept for the next window with the
/// renderer `carried` (see `gpu_keep`) when it drew a frame (`drew`) the usual way (not with frames
/// `copies`d into the window) and its work in flight is done; else let go of. Its `surface` is the
/// window's, let go of either way.
fn keep_or_let_go(
    shared: &Shared,
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
    carried: Option<Carried>,
    drew: bool,
    copies: bool,
) {
    let keeps = !copies && carried.is_some() && crate::gpu_keep::not_kept(&gpu, drew).is_none();
    // (its work done before its surface goes: none of the window's images still held)
    let idle =
        keeps && tooncraft_gpu::wait_for(&gpu.device, gpu.queue.submit([]), KEEP_WAIT, || gpu.watch.is_lost()).is_ok();
    match carried {
        Some((renderer, checked)) if idle => {
            if tooncraft_gpu::let_go_of_surface(surface) {
                shared.gpu_keep.keep(KeptGpu { gpu, renderer, checked }, drew);
            }
        }
        _ => {
            tooncraft_gpu::let_go_of_device_and_surface(gpu, surface);
        }
    }
}

/// Waits `wait` unless the turn of `turn` ends meanwhile; whether it did.
fn stopped_within(shared: &Shared, wait: Duration, turn: u64) -> bool {
    let until = Instant::now() + wait;
    let mut st = shared.state.lock();
    while !turn_over(&st, turn) {
        let now = Instant::now();
        if now >= until {
            return false;
        }
        shared.wake.wait_for(&mut st, until - now);
    }
    true
}

fn draw_until_lost(
    shared: &Shared,
    device: &Device,
    window: &NativeWindow,
    (turn, came): (u64, Instant),
    gl: bool,
    carried: Option<Carried>,
    copies: &mut bool,
) -> Ended {
    let Device { gpu, surface } = device;
    // what made the device and how long its first frame takes, for the log: a canvas reported
    // black says whether any frame reached the screen, and on what
    let info = gpu.adapter.get_info();
    let made = Instant::now();
    let mut told_no_frame = false;
    // (a renderer kept with the device from its last window draws on at once)
    let (mut renderer, mut checked) = carried.map_or((None, false), |(r, checked)| (Some(r), checked));
    let mut config: Option<Shape> = None;
    // the frames drawn off the screen and copied into the window, while `copies`
    let mut copied: Option<CopiedFrames> = None;
    // times in a row the window's surface was refused as it was set up
    let mut unset = 0u32;
    let mut reconfigure = true;
    let mut drew = false;
    // the system's word that it is short of memory, as last acted on
    let mut trims = shared.state.lock().gpu_trims;
    // the screen's refreshes as the system tells them, for when each frame shows on the screen
    // (the stroke's line in the log: see applog::on_screen)
    let refreshes = crate::window::Refreshes::start();
    // tries at the first frame the window's surface refused (see canvas_trouble::never_draws)
    let mut refused = 0u32;
    // and how long they waited for an image in all
    let mut waited = Duration::ZERO;
    // (and whether its display was checked before its first frame: see
    // canvas_trouble::first_frame_check)
    loop {
        if gpu.watch.is_lost() {
            return Ended::Lost { drew };
        }
        if !drew && !told_no_frame && made.elapsed() >= crate::canvas_trouble::NO_FRAME_TOLD_AFTER {
            told_no_frame = true;
            let errors = gpu.watch.errors();
            let backend = format!("{:?}", info.backend);
            log::warn!(
                "{}",
                crate::canvas_trouble::no_frame_line(&backend, &info.name, gl, made.elapsed(), refused, errors)
            );
        }
        if crate::canvas_trouble::never_draws(drew, refused, waited, 0) {
            return Ended::Unusable(format!(
                "its surface refused {refused} times before a first frame, {} ms waited for an image",
                waited.as_millis()
            ));
        }
        let (size, budgets, trim) = {
            let mut st = shared.state.lock();
            // (playing: stepped here, so the canvas plays on however long the interface takes to
            // follow: see `playback_steps`)
            crate::playback_steps::canvas_steps(shared, &mut st);
            // (pointer moves waiting to be taken in: a frame takes them)
            while !turn_over(&st, turn)
                && !st.reconfigure
                && !reconfigure
                && st.drawn == st.editor.revision()
                && st.gpu_trims == trims
                && !crate::moves_waiting(shared)
            {
                // what comes or moves on its own (see idle_frames): pictures unpacked, symbols'
                // frames drawn ahead, sharp pictures sent, the selection's hatching drifting
                let painting = crate::moves_wait_for_frames(shared);
                match crate::idle_frames::idle(&mut st, painting) {
                    Idle::Draw(after, _) => {
                        if !after.is_zero() {
                            shared.wake.wait_for(&mut st, after);
                        }
                        break;
                    }
                    Idle::Look(after) => {
                        shared.wake.wait_for(&mut st, after);
                    }
                    // (woken now and then to look at the device)
                    Idle::Wait(after) => {
                        shared.wake.wait_for(&mut st, after);
                        if gpu.watch.is_lost() {
                            break;
                        }
                    }
                }
                crate::playback_steps::canvas_steps(shared, &mut st);
            }
            if turn_over(&st, turn) {
                return Ended::Stopped(renderer.map(|r| Box::new((r, checked))), drew);
            }
            reconfigure |= std::mem::replace(&mut st.reconfigure, false);
            let trim = std::mem::replace(&mut trims, st.gpu_trims) != st.gpu_trims;
            (st.window_size, st.memory.gpu_budgets(), trim)
        };
        if gpu.watch.is_lost() {
            return Ended::Lost { drew };
        }
        if reconfigure || config.is_none() {
            if *copies {
                let frames = CopiedFrames::new(&gpu.device, size);
                let (width, height) = frames.size();
                config = Some(Shape { width, height, format: tooncraft_gpu::COPIED_FORMAT });
                copied = Some(frames);
            } else {
                // refused (the GPU busy), the next frame tries again
                config =
                    configure(gpu, surface, size).map(|c| Shape { width: c.width, height: c.height, format: c.format });
                unset = if config.is_some() { 0 } else { unset + 1 };
                // an OpenGL ES surface refused again and again: no surface on the window from now
                // on, its frames copied into it
                if crate::canvas_trouble::copies_frames(info.backend == wgpu::Backend::Gl, drew, unset) {
                    log::warn!("{}", crate::canvas_trouble::copied_line(&info.name, unset));
                    *copies = true;
                    reconfigure = true;
                    continue;
                }
            }
            reconfigure = config.is_none();
            if let Some(c) = config.as_ref()
                && renderer.as_ref().is_none_or(|r| r.format() != c.format)
            {
                renderer = Some(Renderer::new(&gpu.device, c.format));
                checked = false;
            }
        }
        let (Some(c), Some(r)) = (config.as_ref(), renderer.as_mut()) else {
            refused += 1;
            std::thread::sleep(Duration::from_millis(16));
            continue;
        };
        // before its first frame, once a device: the canvas shown on it at all (a driver can take
        // the window and draw nothing to see, no error said), else the other way is tried
        if !drew && !checked {
            checked = true;
            if let Err(why) = crate::canvas_trouble::first_frame_check(r, gpu, gl) {
                return Ended::Unusable(why);
            }
        }
        // the GPU shares the device's memory: its pictures' textures, its symbol frames' composites
        // and the composite's own within shares of it (as the device's memory and what is free of
        // it are told now); short of memory, what it keeps only to draw quicker let go of
        r.set_budgets(budgets);
        if trim {
            let freed = r.trim();
            log::warn!(
                "the system is short of memory: {} MB of the GPU's textures let go of, {} MB kept",
                freed >> 20,
                r.texture_bytes().total() >> 20
            );
        }
        let asked = Instant::now();
        let frame = if copied.is_some() {
            None
        } else {
            Some(match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(f) => f,
                wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                    reconfigure = true;
                    f
                }
                // (an unconfigured surface says Validation: configured again, never waited on for good)
                got @ (wgpu::CurrentSurfaceTexture::Outdated
                | wgpu::CurrentSurfaceTexture::Lost
                | wgpu::CurrentSurfaceTexture::Validation) => {
                    let said = crate::applog::surface_said(&got);
                    crate::applog::surface_trouble(&format!("{said} at {}\u{d7}{}: set up again", c.width, c.height));
                    reconfigure = true;
                    refused += 1;
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                got @ wgpu::CurrentSurfaceTexture::Timeout => {
                    crate::applog::surface_trouble(&format!("{}: tried again", crate::applog::surface_said(&got)));
                    refused += 1;
                    waited += asked.elapsed();
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                wgpu::CurrentSurfaceTexture::Occluded => {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
            })
        };
        // (the window's image taken before the frame is gathered, so the pen's moves it takes in
        // are the latest when the image comes: waiting for one after them would show them older)
        let view = match (frame.as_ref(), copied.as_ref()) {
            (Some(f), _) => f.texture.create_view(&wgpu::TextureViewDescriptor::default()),
            (None, Some(frames)) => frames.view(),
            (None, None) => continue,
        };
        // the session held only to take what the frame's heavy pictures are made from and to
        // gather the frame: its pictures are made, sent and its commands made with it let go, so
        // the app's thread never waits on them
        let time = shared.started.elapsed().as_secs_f32();
        shared.state.lock().sharp.set_target((c.width, c.height), r.sharp_sending());
        let gathered = crate::gather_away(shared, time, |st| st.window_size == size && !turn_over(st, turn));
        let Some((gathered, _)) = gathered.filter(|_| !gpu.watch.is_lost()) else {
            // the window resized or let go of, or the device lost, while the frame was made:
            // nothing drawn into its image (the loop's top sets up again, stops or makes another)
            drop(view);
            if let Some(frame) = frame {
                tooncraft_gpu::let_go_of_image(frame, &gpu.watch);
            }
            continue;
        };
        let started = Instant::now();
        let errors = gpu.watch.errors();
        let commands = crate::paint(&gathered, r, &gpu.device, &gpu.queue, &view, (c.width, c.height));
        gpu.queue.submit([commands]);
        let errors = gpu.watch.errors().saturating_sub(errors);
        // (lost as the frame was sent: its image let go of, never presented, which a lost device
        // refuses keeping the image held; the loop's top makes another device)
        if gpu.watch.is_lost() {
            drop(view);
            if let Some(frame) = frame {
                tooncraft_gpu::let_go_of_image(frame, &gpu.watch);
            }
            continue;
        }
        // exports smooth their frames on this device while it lasts
        if shared.export_gpu.lock().is_none() {
            let watch = Some(gpu.watch.clone());
            *shared.export_gpu.lock() =
                Some(crate::export_frames::ExportGpu { device: gpu.device.clone(), queue: gpu.queue.clone(), watch });
        }
        match (frame, copied.as_ref()) {
            (Some(frame), _) => gpu.queue.present(frame),
            // read back, and copied into the window's own buffer
            (None, Some(frames)) => {
                let shown = frames.pixels(gpu).and_then(|px| crate::window::show_copied(window, &px, frames.size()));
                if let Err(e) = shown {
                    crate::applog::surface_trouble(&format!("a frame wasn't copied into the window: {e}"));
                    refused += 1;
                    reconfigure = true;
                    std::thread::sleep(Duration::from_millis(16));
                    continue;
                }
            }
            (None, None) => {}
        }
        let shows = refreshes.as_ref().and_then(|r| r.on_screen(Instant::now(), shared.started));
        shared.frame_shown(&gathered, started.elapsed(), shows);
        shared.gpu_memory_look(r, &gpu.device);
        if !drew {
            if crate::canvas_trouble::never_draws(drew, refused, waited, errors) {
                return Ended::Unusable(format!("{errors} error(s) as its first frame was made"));
            }
            // the window shows a frame of its own: the interface's cover over it comes off
            shared.shown_turn.shown(turn);
            drew = true;
            shared.state.lock().canvas_watch.made();
            crate::applog::gpu_start(crate::applog::GpuStart::Drew, Some(gpu));
            // the effects' blurs and large batches of brush stamps on it too, once the canvas shows
            // (their compute pipelines kept the first frame waiting, the canvas black meanwhile)
            crate::effects_gpu::gpu_work_on(gpu, turn);
            let way = if copied.is_some() { " copied into the window" } else { "" };
            let (backend, format) = (format!("{:?}", info.backend), format!("{:?}{way}", c.format));
            log::info!(
                "{}",
                crate::canvas_trouble::first_frame_line(
                    &backend,
                    &info.name,
                    gl,
                    (c.width, c.height),
                    &format,
                    made.elapsed(),
                    came.elapsed()
                )
            );
        }
    }
}

/// Sets the surface up for `size` pixels in a format that isn't sRGB (the canvas's colours are
/// sent as they are), or none while the GPU refuses it.
fn configure(gpu: &Gpu, surface: &wgpu::Surface<'_>, size: (u32, u32)) -> Option<wgpu::SurfaceConfiguration> {
    let caps = surface.get_capabilities(&gpu.adapter);
    let Some(format) = caps.formats.iter().copied().find(|f| !f.is_srgb()).or_else(|| caps.formats.first().copied())
    else {
        crate::applog::surface_trouble("the GPU offers no format to draw it in");
        return None;
    };
    let Some(mut config) = surface.get_default_config(&gpu.adapter, size.0.max(1), size.1.max(1)) else {
        crate::applog::surface_trouble(&format!("no setup the GPU takes for {}\u{d7}{}", size.0, size.1));
        return None;
    };
    config.format = format;
    config.view_formats = Vec::new();
    config.present_mode = wgpu::PresentMode::Fifo;
    if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
        config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
    }
    tooncraft_gpu::configure_surface(&gpu.device, surface, &config).then_some(config)
}
