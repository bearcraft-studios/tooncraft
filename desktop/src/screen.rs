//! The window's surface and its device: each frame the core's renderer draws the canvas, and egui
//! draws the interface over it.

use std::sync::Arc;
use std::time::Duration;

use tooncraft_core::Session;
use tooncraft_core::applog;
use tooncraft_core::gpu::{Gpu, Renderer};
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

pub struct Screen {
    pub window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    /// None while the window has no size (minimised) or the GPU refused it.
    config: Option<wgpu::SurfaceConfiguration>,
    /// The device, and what it has been through: one its driver lost is made again.
    gpu: Gpu,
    /// Devices lost so far.
    losses: u32,
    /// The device has drawn a frame (the GPU start record says so once).
    drew: bool,
    /// Its backend, as an index of the start's order (see `gpu_start`).
    backend: usize,
    pub egui: egui_winit::State,
    /// Made for the surface's format.
    renderer: egui_wgpu::Renderer,
    /// The canvas's, made for the surface's format.
    canvas: Renderer,
    format: wgpu::TextureFormat,
    /// The interface asked for a frame this much later (the text caret's blink).
    pub repaint_after: Option<Duration>,
    /// The faces taken in for characters the interface font lacks.
    fallbacks: crate::fallback_fonts::FallbackFonts,
}

impl Screen {
    /// The window's device on the first backend of `plan`'s order, from `first` on, that can make
    /// one on a GPU; on the system's software renderer only when none can (see
    /// `desktop_start::start_window`); why each failed if none can.
    pub fn new(
        window: Arc<Window>,
        display: &OwnedDisplayHandle,
        plan: &crate::gpu_start::Plan,
        first: usize,
    ) -> Result<Screen, String> {
        applog::desktop_start::start_window(&plan.order, first, |index, backend, software_too| {
            // (watched for a hang while it keeps the window's thread)
            let _step = crate::gpu_start::Step::begin();
            Screen::on(Arc::clone(&window), display, index, backend, software_too).inspect_err(|e| {
                if let applog::desktop_start::Refused::Failed(e) = e {
                    log::error!("graphics backend {backend:?} couldn't start: {e}");
                }
            })
        })
        .map_err(|failed| failed.join("; "))
    }

    /// The window's device on `backend` (`index` of the start's order): refused when the GPU it
    /// would draw with is the system's software renderer, unless `software_too`.
    fn on(
        window: Arc<Window>,
        display: &OwnedDisplayHandle,
        index: usize,
        backend: wgpu::Backend,
        software_too: bool,
    ) -> Result<Screen, applog::desktop_start::Refused> {
        use applog::desktop_start::Refused;
        // the GPU start record says how far it got, for a driver that takes the app down or hangs
        // (from before the instance loads the backend's driver)
        let instance = crate::gpu_start::instance_for(index, backend, || {
            let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()));
            desc.backends = wgpu::Backends::from(backend);
            wgpu::Instance::new(desc)
        })
        .map_err(Refused::Failed)?;
        // (its errors logged, never a panic: wgpu's own handler panics at the first)
        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|e| Refused::Failed(format!("the window's surface: {e}")))?;
        // the GPU it would draw with, before its device is made: the software renderer waits for
        // the other backends (an old GPU its own backend leaves out may draw on the next)
        if let Some(picked) = Gpu::picked_for(&instance, &surface)
            && !applog::desktop_start::takes_gpu(picked.device_type, software_too)
        {
            return Err(Refused::Software(picked.name));
        }
        let gpu = Gpu::for_surface(instance, &surface).map_err(Refused::Failed)?;
        if gpu.adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            log::warn!(
                "the window draws on the software renderer ({}): every frame on the processor, many times slower \
                 than a GPU",
                gpu.adapter.get_info().name
            );
        }
        crate::gpu_start::made(index, &gpu.adapter.get_info());
        let size = window.inner_size();
        let config = configure(&gpu, &surface, size.width, size.height);
        let format = config.as_ref().map_or(wgpu::TextureFormat::Bgra8Unorm, |c| c.format);
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, egui_wgpu::RendererOptions::default());
        let canvas = Renderer::new(&gpu.device, format);
        let ctx = egui::Context::default();
        crate::ui::prepare(&ctx);
        // the window's thread watched for a frame it doesn't finish
        watch_frames();
        tell_display(&window);
        let mut egui = egui_winit::State::new(
            ctx,
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            usize::try_from(gpu.device.limits().max_texture_dimension_2d).ok(),
        );
        // the clipboard keys come as key presses, so shortcuts can have them (each frame's text
        // fields get their clipboard events from them: `ui::clipboard_events`)
        egui.set_clipboard_shortcuts(false);
        Ok(Screen {
            window,
            surface,
            config,
            gpu,
            losses: 0,
            drew: false,
            backend: index,
            egui,
            renderer,
            canvas,
            format,
            repaint_after: None,
            fallbacks: crate::fallback_fonts::FallbackFonts::default(),
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        tell_display(&self.window);
        self.config = configure(&self.gpu, &self.surface, width, height);
        if let Some(format) = self.config.as_ref().map(|c| c.format).filter(|f| *f != self.format) {
            self.format = format;
            self.renderer = egui_wgpu::Renderer::new(&self.gpu.device, format, egui_wgpu::RendererOptions::default());
            self.canvas = Renderer::new(&self.gpu.device, format);
        }
    }

    /// A device its driver lost draws nothing more: a new one on the same window, with new
    /// renderers (the canvas's pictures live on the CPU and are sent again; the interface's font
    /// atlas is sent again here, its pictures as they are made again). False while none can be
    /// made (the next frame tries again).
    fn remake(&mut self) -> bool {
        let gpu = match Gpu::for_surface(self.gpu.instance.clone(), &self.surface) {
            Ok(g) => g,
            Err(e) => {
                log::error!("a new GPU device after the last was lost: {e}");
                return false;
            }
        };
        self.losses += 1;
        log::warn!("drawing again on a new GPU device ({} lost so far)", self.losses);
        self.gpu = gpu;
        self.drew = false;
        let size = self.window.inner_size();
        self.config = configure(&self.gpu, &self.surface, size.width, size.height);
        self.format = self.config.as_ref().map_or(self.format, |c| c.format);
        self.renderer = egui_wgpu::Renderer::new(&self.gpu.device, self.format, egui_wgpu::RendererOptions::default());
        self.canvas = Renderer::new(&self.gpu.device, self.format);
        let atlas = self.egui.egui_ctx().fonts(|f| f.image());
        let delta = egui::epaint::ImageDelta::full(atlas, egui::epaint::TextureAtlas::texture_options());
        self.renderer.update_texture(&self.gpu.device, &self.gpu.queue, egui::TextureId::default(), &delta);
        true
    }

    /// Runs the interface (`run`) and shows it: over the canvas of `session` when `canvas`, else
    /// over the projects screen's colour.
    pub fn frame(&mut self, session: &Session, canvas: bool, run: impl FnMut(&mut egui::Ui)) {
        let started = std::time::Instant::now();
        let _in_frame = InFrame::begin();
        // the window's first frame is the start's last step, watched for a hang
        let _step = (!self.drew).then(crate::gpu_start::Step::begin);
        crate::ui::follow_theme(session);
        // the interface's size for the window as it is now (before its input is taken in points)
        let size = self.window.inner_size();
        let scale = self.window.scale_factor() as f32;
        let window = (size.width as f32, size.height as f32);
        // the monitor it is on (Automatic goes by it; the window's own size when the system won't say)
        let monitor = self.window.current_monitor().map(|m| m.size()).filter(|m| m.width > 0 && m.height > 0);
        let screen = monitor.map_or(window, |m| (m.width as f32, m.height as f32));
        crate::ui::follow_interface_size(self.egui.egui_ctx(), session, window, screen, scale);
        let picked = session.interface_size_index();
        let mut raw = self.egui.take_egui_input(&self.window);
        crate::ui::clipboard_events(&mut raw.events, || self.egui.clipboard_text());
        #[cfg(feature = "drive")]
        crate::drive::feed(&mut raw);
        let mut run = run;
        let ctx = self.egui.egui_ctx().clone();
        // faces read since for characters the interface font lacks draw from this frame
        self.fallbacks.take_in(&ctx);
        let output = ctx.run_ui(raw, |ui| run(ui));
        let ran = started.elapsed();
        self.fallbacks.look(&output.shapes);
        self.draw(output, session, canvas);
        // a slow frame goes in the log with where its time went (the canvas's own part says more)
        let took = started.elapsed();
        let ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
        if ms >= applog::slow_frame_ms() {
            let parts = format!(
                "laid out in {} ms, drawn in {} ms ({})",
                ran.as_millis(),
                took.saturating_sub(ran).as_millis(),
                if canvas { "the editor, with the canvas" } else { "the projects screen" }
            );
            session.note_interface_frame(ms, parts);
        }
        // another size picked (its row or its keys): drawn at it at once
        if session.interface_size_index() != picked {
            self.window.request_redraw();
        }
        // while characters are being looked up, a frame soon to take their faces in
        if self.fallbacks.finding() {
            let soon = Duration::from_millis(30);
            self.repaint_after = Some(self.repaint_after.map_or(soon, |d| d.min(soon)));
        }
    }

    fn draw(&mut self, output: egui::FullOutput, session: &Session, canvas: bool) {
        let egui::FullOutput { platform_output, mut textures_delta, shapes, pixels_per_point, viewport_output } =
            output;
        let delay = viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        self.repaint_after = delay.filter(|d| !d.is_zero() && *d < Duration::from_secs(3600));
        // a pen read by the app itself (on Wayland) shows the cursor the mouse would
        crate::pen::set_cursor(platform_output.cursor_icon);
        self.egui.handle_platform_output(&self.window, platform_output);
        if self.gpu.watch.is_lost() && !self.remake() {
            self.window.request_redraw();
            return;
        }
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        for (id, deltas) in std::mem::take(&mut textures_delta.set) {
            for delta in &deltas {
                self.renderer.update_texture(device, queue, id, delta);
            }
        }
        for id in std::mem::take(&mut textures_delta.free) {
            self.renderer.free_texture(&id);
        }
        let Some(config) = self.config.as_ref() else { return };
        let size = (config.width, config.height);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            // (an unconfigured surface says Validation: configured again, never left blank)
            got @ (wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Lost
            | wgpu::CurrentSurfaceTexture::Validation) => {
                let said = applog::surface_said(&got);
                applog::surface_trouble(&format!("{said} at {}\u{d7}{}: set up again", size.0, size.1));
                self.resize(size.0, size.1);
                self.window.request_redraw();
                return;
            }
            got @ wgpu::CurrentSurfaceTexture::Timeout => {
                applog::surface_trouble(&format!("{}: the frame left out", applog::surface_said(&got)));
                return;
            }
            wgpu::CurrentSurfaceTexture::Occluded => return,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let canvas = canvas.then(|| session.render(&mut self.canvas, &self.gpu.device, &self.gpu.queue, &view, size));
        let clear = {
            let k = crate::ui::looks().background;
            let v = |s: u32| f64::from((k >> s) & 0xFF) / 255.0;
            wgpu::Color { r: v(16), g: v(8), b: v(0), a: 1.0 }
        };
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        let jobs = self.egui.egui_ctx().tessellate(shapes, pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [size.0, size.1], pixels_per_point };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("interface") });
        let uploads = self.renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("interface"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    // over the canvas, or a cleared screen
                    ops: wgpu::Operations {
                        load: if canvas.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(clear) },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        queue.submit(canvas.into_iter().chain(uploads).chain([encoder.finish()]));
        // (lost as the frame was sent: its image let go of unpresented, as a lost device refuses a
        // present and keeps the image held; the next frame makes a new device)
        if self.gpu.watch.is_lost() {
            drop(view);
            tooncraft_core::gpu::let_go_of_image(frame, &self.gpu.watch);
            self.window.request_redraw();
            return;
        }
        self.window.pre_present_notify();
        queue.present(frame);
        if !self.drew {
            self.drew = true;
            crate::gpu_start::drew(self.backend, &self.gpu.adapter.get_info());
            // the effects' blurs and large batches of brush stamps on it too, once the window shows
            // (their compute pipelines kept its first frame waiting; a device made again after a
            // loss takes them over the same way)
            tooncraft_core::effects_gpu::blur_effects_on(&self.gpu);
            tooncraft_core::effects_gpu::stamps_on(&self.gpu);
        }
        // the interface asked for another frame at once (an animation running)
        let again = viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == Duration::ZERO);
        if again {
            self.window.request_redraw();
        }
    }
}

/// The window and its monitor, told to the log when they change (its size, scale, refresh rate,
/// full screen).
fn tell_display(window: &Window) {
    let size = window.inner_size();
    let refresh = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f32 / 1000.0);
    applog::display_changed(applog::DisplayFacts {
        width: size.width,
        height: size.height,
        density: window.scale_factor() as f32,
        rotation: 0,
        refresh_hz: refresh,
        multi_window: false,
        full_screen: window.fullscreen().is_some(),
    });
}

/// When the frame the window's thread is in began (ms since [`watch_frames`] began), 0 between
/// frames.
static FRAME_BEGAN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static WATCH_STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The time on the watch's clock, ms (from 1: 0 says no frame).
fn watch_ms() -> u64 {
    let start = WATCH_STARTED.get_or_init(std::time::Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX).saturating_add(1)
}

/// A frame under way, for the watch: begun as it is made, over as it goes.
struct InFrame;

impl InFrame {
    fn begin() -> InFrame {
        FRAME_BEGAN.store(watch_ms(), std::sync::atomic::Ordering::Release);
        InFrame
    }
}

impl Drop for InFrame {
    fn drop(&mut self) {
        FRAME_BEGAN.store(0, std::sync::atomic::Ordering::Release);
    }
}

/// Watches the window's thread on a thread of its own (once): a frame it hasn't finished in the
/// core's stall time is told while it lasts, and how long it took once it ends (the core's
/// ThreadWatch: the same bounds as the tablet's). A file dialog a frame waits on counts too.
fn watch_frames() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = watch_ms();
        let spawned = std::thread::Builder::new().name("window watch".into()).spawn(|| {
            let watch = applog::ThreadWatch::default();
            let look = std::time::Duration::from_millis(applog::WATCH_LOOK_MS);
            loop {
                std::thread::sleep(look);
                let now = watch_ms();
                let began = FRAME_BEGAN.load(std::sync::atomic::Ordering::Acquire);
                // between frames the thread is free: as good as an answer now
                let answered = if began == 0 { now } else { began };
                if let Some(told) = watch.look(now, answered) {
                    watch
                        .tell(told, "    in a frame of the window's (a file dialog it waits on counts too)".to_owned());
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("the window's thread isn't watched: {e}");
        }
    });
}

/// Sets the surface up for a window of `width` by `height` pixels: none while it has no size or
/// the GPU refuses it (the next resize or frame tries again).
fn configure(gpu: &Gpu, surface: &wgpu::Surface<'_>, width: u32, height: u32) -> Option<wgpu::SurfaceConfiguration> {
    if width == 0 || height == 0 {
        return None;
    }
    let caps = surface.get_capabilities(&gpu.adapter);
    // egui draws in gamma space: a format that isn't sRGB shows its colours as given
    let Some(format) = caps.formats.iter().copied().find(|f| !f.is_srgb()).or_else(|| caps.formats.first().copied())
    else {
        applog::surface_trouble("the GPU offers no format to draw it in");
        return None;
    };
    let Some(mut config) = surface.get_default_config(&gpu.adapter, width, height) else {
        applog::surface_trouble(&format!("no setup the GPU takes for {width}\u{d7}{height}"));
        return None;
    };
    config.format = format;
    config.view_formats = Vec::new();
    config.present_mode = wgpu::PresentMode::Fifo;
    tooncraft_core::gpu::configure_surface(&gpu.device, surface, &config).then_some(config)
}
