//! From a new device to the canvas's first frame, step by step, and what a frame costs after, on
//! every GPU this machine offers each backend (Vulkan, Direct3D 12, OpenGL), the system's software
//! renderer among them (Direct3D 12's WARP on Windows): what a window shows black waits on as a
//! project opens, and how much slower a software renderer draws than a GPU.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::time::{Duration, Instant};

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::Raster;
use tooncraft_gpu::blur::Blur;
use tooncraft_gpu::stamps::Stamps;
use tooncraft_gpu::{DeviceWatch, Frame, FrameLayer, Gpu, Renderer, UNMOVED, read_texture_rect, wgpu};

mod opengl_thread;

/// The canvas (a 1080p project) and the window it is shown in.
const CANVAS: (u32, u32) = (1920, 1080);
const WINDOW: (u32, u32) = (1600, 1000);
/// The project's layers, each painted over most of the page.
const LAYERS: usize = 6;
/// Frames timed after the first, of each kind.
const FRAMES: usize = 15;

/// What a canvas's start and frames took on one GPU.
#[derive(Debug)]
struct Took {
    name: String,
    backend: wgpu::Backend,
    kind: wgpu::DeviceType,
    device: Duration,
    compute: Duration,
    renderer: Duration,
    /// The renderer made on a second device of the same GPU, its pipelines one after another (as
    /// before): after the first (a driver's own cache may hold its pipelines by then), so a bound on
    /// what side by side saves that favours one after another.
    in_turn: Duration,
    check: Duration,
    first: Duration,
    /// The median of [`FRAMES`]: a stroke's frame (a 256² part of one layer painted), and a frame
    /// of the view moved (nothing painted).
    stroke: Duration,
    moved: Duration,
}

impl Took {
    /// From asking for the device to the first frame drawn, without the effects' compute
    /// pipelines (made after it) and with them (made before it).
    fn to_first(&self) -> Duration {
        self.device + self.renderer + self.check + self.first
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v.get(v.len() / 2).copied().unwrap_or_default()
}

/// Waits until the GPU is done with `target` (one pixel read back).
fn finish(gpu: &Gpu, target: &wgpu::Texture) {
    read_texture_rect(gpu, target, (0, 0), (1, 1)).unwrap();
}

/// A canvas started on `adapter` and drawn (see [`Took`]); none if it gives no device.
fn timed_on(instance: &wgpu::Instance, adapter: wgpu::Adapter) -> Option<Took> {
    let info = adapter.get_info();
    let started = Instant::now();
    let (device, queue) = match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("first frame"),
        required_limits: adapter.limits(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    })) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{} ({:?}): no device: {e}", info.name, info.backend);
            return None;
        }
    };
    let device_took = started.elapsed();
    let watch = DeviceWatch::on(&device);
    let gpu = Gpu { instance: instance.clone(), adapter, device, queue, watch };
    let started = Instant::now();
    let blur = Blur::new(&gpu).is_some();
    let stamps = Stamps::new(&gpu).is_ok();
    let compute = started.elapsed();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let started = Instant::now();
    let mut r = Renderer::new(&gpu.device, format);
    let renderer = started.elapsed();
    let in_turn = match pollster::block_on(gpu.adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("first frame, in turn"),
        required_limits: gpu.adapter.limits(),
        ..Default::default()
    })) {
        Ok((second, _)) => {
            let started = Instant::now();
            drop(Renderer::new_in_turn(&second, format));
            started.elapsed()
        }
        Err(_) => Duration::ZERO,
    };
    let started = Instant::now();
    let (shown, _) = r.check_display(&gpu);
    let check = started.elapsed();
    let mut layers: Vec<Raster> = (0..LAYERS)
        .map(|i| {
            let mut ink = Raster::new(CANVAS.0, CANVAS.1);
            let shade = 40 + 30 * i as u8;
            let (w, h) = (CANVAS.0 - 200, CANVAS.1 - 200);
            ink.paste(100, 100, w, h, &vec![shade; (w * h * 4) as usize]);
            ink
        })
        .collect();
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("window"),
        size: wgpu::Extent3d { width: WINDOW.0, height: WINDOW.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    // the page fitted in the window with a margin
    let k = 0.75;
    let placed = |dx: f32| {
        [
            k,
            0.0,
            0.0,
            k,
            (WINDOW.0 as f32 - k * CANVAS.0 as f32) / 2.0 + dx,
            (WINDOW.1 as f32 - k * CANVAS.1 as f32) / 2.0,
        ]
    };
    let draw = |r: &mut Renderer, layers: &[Raster], revision: u64, at: [f32; 6]| {
        let frame = Frame {
            canvas: CANVAS,
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: layers
                .iter()
                .enumerate()
                .map(|(i, pixels)| {
                    Layered::One(FrameLayer {
                        nested: None,
                        id: i as u64 + 1,
                        pixels,
                        opacity: 1.0,
                        tint: None,
                        transform: UNMOVED,
                        nearest: false,
                        blend: if i == 2 { BlendMode::Multiply } else { BlendMode::Normal },
                    })
                })
                .collect(),
            selection: None,
            revision,
        };
        let commands = r.render(&gpu.device, &gpu.queue, &frame, &view, WINDOW, at, [0.2, 0.2, 0.2, 1.0]);
        gpu.queue.submit([commands]);
        finish(&gpu, &target);
    };
    let started = Instant::now();
    draw(&mut r, &layers, 1, placed(0.0));
    let first = started.elapsed();
    let mut revision = 1;
    let strokes = (0..FRAMES)
        .map(|n| {
            let at = 200 + 40 * n as i32;
            layers[3].paste(at, 300, 256, 256, &vec![250u8; 256 * 256 * 4]);
            revision += 1;
            let started = Instant::now();
            draw(&mut r, &layers, revision, placed(0.0));
            started.elapsed()
        })
        .collect();
    let moved = (0..FRAMES)
        .map(|n| {
            let started = Instant::now();
            draw(&mut r, &layers, revision, placed(n as f32 * 3.0));
            started.elapsed()
        })
        .collect();
    let took = Took {
        name: info.name.clone(),
        backend: info.backend,
        kind: info.device_type,
        device: device_took,
        compute,
        renderer,
        in_turn,
        check,
        first,
        stroke: median(strokes),
        moved: median(moved),
    };
    println!(
        "{:?} {} ({:?}): device {:.1} ms, the effects' compute pipelines {:.1} ms (blur {blur}, stamps {stamps}), \
         renderer {:.1} ms (its pipelines one after another on a second device: {:.1} ms), display check {:.1} ms ({shown:?}), first frame {:.1} ms: {:.1} ms to the first frame \
         ({:.1} ms with the compute pipelines before it); then a stroke's frame {:.2} ms, a moved view's {:.2} ms",
        took.backend,
        took.name,
        took.kind,
        ms(took.device),
        ms(took.compute),
        ms(took.renderer),
        ms(took.in_turn),
        ms(took.check),
        ms(took.first),
        ms(took.to_first()),
        ms(took.to_first() + took.compute),
        ms(took.stroke),
        ms(took.moved),
    );
    Some(took)
}

/// Every adapter of `backends` timed, each on a device of its own (OpenGL's one the system picks).
fn timed(backends: wgpu::Backends) -> Vec<Took> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    let adapters = if backends == wgpu::Backends::GL {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).into_iter().collect()
    } else {
        pollster::block_on(instance.enumerate_adapters(backends))
    };
    if adapters.is_empty() {
        eprintln!("no GPU on {backends:?}");
    }
    adapters.into_iter().filter_map(|a| timed_on(&instance, a)).collect()
}

/// The canvas's start and frames on every GPU here (and the software renderer), printed. A
/// hardware GPU reaches its first frame within [`FIRST_AT_MOST`]; a software renderer draws a
/// stroke's frame many times slower than the slowest GPU here (what an old PC whose GPU wgpu
/// leaves out drew with). A timing: run alone, in release (`--release -- --ignored --nocapture
/// --test-threads=1`).
#[test]
#[ignore = "a timing: run alone, in release"]
fn a_canvas_from_its_device_to_its_first_frame_and_after() {
    let mut all = timed(wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL);
    all.extend(opengl_thread::on_lasting_thread(|| timed(wgpu::Backends::GL)));
    let hardware: Vec<&Took> = all.iter().filter(|t| t.kind != wgpu::DeviceType::Cpu).collect();
    let software: Vec<&Took> = all.iter().filter(|t| t.kind == wgpu::DeviceType::Cpu).collect();
    let slowest = hardware.iter().map(|t| t.stroke).max().unwrap_or_default();
    for t in &software {
        let slower = t.stroke.as_secs_f64() / slowest.as_secs_f64().max(1e-6);
        println!(
            "the software renderer {} ({:?}) draws a stroke's frame {slower:.0}x slower than the slowest GPU here",
            t.name, t.backend,
        );
        assert!(slower >= SOFTWARE_SLOWER, "{slower}");
    }
    for t in &hardware {
        assert!(t.to_first() <= FIRST_AT_MOST, "{} ({:?}): {:?} to the first frame", t.name, t.backend, t.to_first());
    }
}

/// How many times slower than the slowest GPU here a software renderer draws a stroke's frame at
/// the least.
const SOFTWARE_SLOWER: f64 = 10.0;

/// The longest a GPU here may take from asking for its device to the first frame drawn.
const FIRST_AT_MOST: Duration = Duration::from_millis(4000);

/// A renderer kept for the canvas's next window (the core keeps its device between windows) lets go
/// of every picture of the project it drew, keeping only its pipelines, and draws the next project
/// right: its layer of the same id and a first frame of the same revision show none of the first
/// project's pictures.
#[test]
fn a_renderer_kept_for_another_window_holds_no_pictures_and_draws_the_next_project_right() {
    let Ok(gpu) = Gpu::headless() else {
        eprintln!("skipped: no GPU");
        return;
    };
    let (w, h) = (64, 64);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("window"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut r = Renderer::new(&gpu.device, format);
    let middle = |r: &mut Renderer, ink: &Raster| {
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: ink,
                opacity: 1.0,
                tint: None,
                transform: UNMOVED,
                nearest: false,
                blend: BlendMode::Normal,
            })],
            selection: None,
            revision: 1,
        };
        let commands = r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), UNMOVED, [0.2, 0.2, 0.2, 1.0]);
        gpu.queue.submit([commands]);
        let px = read_texture_rect(&gpu, &target, (w / 2, h / 2), (1, 1)).unwrap();
        [px[0], px[1], px[2], px[3]]
    };
    let mut red = Raster::new(w, h);
    red.paste(0, 0, w, h, &[255, 0, 0, 255].repeat((w * h) as usize));
    assert_eq!(middle(&mut r, &red), [255, 0, 0, 255], "the first project's red layer");
    assert!(r.texture_bytes().total() > 0);
    let freed = r.let_go_of_pictures();
    assert!(freed > 0, "its pictures let go of");
    assert_eq!(r.texture_bytes().total(), 0, "nothing of the first project held");
    // the next project: its layer 1 holds nothing, its first frame is revision 1 too
    let blank = Raster::new(w, h);
    assert_eq!(middle(&mut r, &blank), [255, 255, 255, 255], "the paper alone, none of the red");
}
