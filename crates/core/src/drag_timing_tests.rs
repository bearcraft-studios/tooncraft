//! Dragging an imported SVG with the transform tool over a 1920 × 1080 canvas with painted rows
//! under it: what each frame of the drag costs (the move taken in, the frame gathered and its
//! pictures made, then sent and drawn on the GPU where there is one) and what it does again.

use std::time::{Duration, Instant};

use tooncraft_engine::project::{Drawing, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;
use tooncraft_gpu::{Gpu, Renderer, wgpu};

use crate::editor::Tool;
use crate::touch::{Phase, PointerEvent, PointerKind};
use crate::{Session, gather_away, paint};

pub(super) const W: u32 = 1920;
pub(super) const H: u32 = 1080;
/// The drag's frames, and how far each moves (screen pixels).
const FRAMES: usize = 60;
const STEP: f32 = 2.0;

/// A layer painted one colour over its left `cover` part.
pub(super) fn painted(shade: u8, cover: f32) -> Raster {
    let mut r = Raster::new(W, H);
    let w = (W as f32 * cover) as u32;
    r.paste(0, 0, w, H, &[shade, shade / 2, 40, 255].repeat((w * H) as usize));
    r
}

/// A `W` × `H` project of three rows, each a drawing of one painted layer.
fn project() -> Project {
    let mut p = Project::new("drag", W, H, 24);
    let mut rows = Vec::new();
    for i in 0..3u8 {
        let mut row = p.new_animation_layer(&format!("Row {i}"));
        let mut d: Drawing = p.new_drawing(1, 1);
        d.layers[0].pixels = painted(60 + 50 * i, 1.0 - f32::from(i) * 0.25);
        row.drawings = vec![d];
        rows.push(row);
    }
    p.scenes[0].layers = rows;
    p
}

/// A plain SVG of `3 · n` filled and stroked shapes over 600 × 400 (in rows of four sets).
pub(super) fn svg(n: u32) -> String {
    let mut s = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400">"#);
    for i in 0..n {
        let x = 20 + (i % 4) * 140 + (i / 4) % 7;
        s += &format!(
            r##"<rect x="{x}" y="20" width="120" height="90" fill="#3080d0" stroke="#102040" stroke-width="4"/>"##
        );
        s += &format!(r##"<circle cx="{}" cy="200" r="55" fill="#e04030"/>"##, x + 60);
        s += &format!(
            r##"<path d="M{x} 380 C{} 280 {} 280 {} 380 Z" fill="#40b060" stroke="#000" stroke-width="3"/>"##,
            x + 30,
            x + 90,
            x + 120
        );
    }
    s + "</svg>"
}

/// A session on the project with the SVG on top of the first row, fitted to a 2000 × 1200 screen,
/// the transform tool in hand on the SVG's group.
fn session(sets: u32) -> std::sync::Arc<Session> {
    let s = Session::new();
    s.with(|st| st.editor.open(project(), &EditState::default()));
    s.set_viewport(2000.0, 1200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.with(|st| assert!(st.editor.import_svg("Shapes.svg", svg(sets).as_bytes()).is_ok()));
    s.tap_tool(Tool::Pointer);
    s
}

fn event(phase: Phase, at: (f32, f32)) -> PointerEvent {
    PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Mouse,
        x: at.0,
        y: at.1,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time: 0.0,
    }
}

fn target(gpu: &Gpu) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: 2000, height: 1200, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// What a drag's frames took on average: taking the move in, the gizmo asked for, gathering the
/// frame (its pictures made included), sending and drawing it; the texture writes a frame sent.
#[derive(Debug, Default)]
pub(super) struct Costs {
    pub input: Duration,
    pub gizmo: Duration,
    pub gather: Duration,
    pub draw: Duration,
    /// Of `draw`, making and sending the commands (the rest waits for the GPU).
    pub encode: Duration,
    pub writes: usize,
    /// The pixels the composite's draws laid, in canvases.
    pub laid: f64,
    /// The bindings a frame's composite made (the most of any frame).
    pub binds: u64,
    /// Drawing a frame where nothing moved (the view drawn again alone).
    pub still: Duration,
    /// The first frame of all: every picture made and sent.
    pub first: Duration,
    /// Taking in the press and the lift (the whole stroke or move begun and ended).
    pub ends: Duration,
}

impl Costs {
    pub fn total(&self) -> Duration {
        self.input + self.gizmo + self.gather + self.draw
    }
}

/// Drags the SVG's group `FRAMES` frames, drawing each (on `gpu` when there is one), and what
/// the frames took on average.
fn drag(s: &Session, gpu: Option<&Gpu>) -> Costs {
    drag_with(s, gpu, 1, STEP)
}

/// As [`drag`], each frame taking `samples` moves that go `step` screen pixels between them.
pub(super) fn drag_with(s: &Session, gpu: Option<&Gpu>, samples: usize, step: f32) -> Costs {
    let mut r = gpu.map(|g| Renderer::new(&g.device, wgpu::TextureFormat::Rgba8Unorm));
    let out = gpu.map(target);
    let view = out.as_ref().map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
    let mut frame = |c: &mut Costs| {
        let t = Instant::now();
        let (g, _) = gather_away(&s.shared, 0.0, |_| true).expect("gathered");
        c.gather += t.elapsed();
        if let (Some(gpu), Some(r), Some(view)) = (gpu, r.as_mut(), view.as_ref()) {
            let t = Instant::now();
            let commands = paint(&g, r, &gpu.device, &gpu.queue, view, (2000, 1200));
            gpu.queue.submit([commands]);
            c.encode += t.elapsed();
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            c.draw += t.elapsed();
            c.writes += r.writes();
            c.laid += r.laid_pixels() as f64 / f64::from(W * H);
            c.binds = c.binds.max(r.binds_made());
        }
    };
    // the first frame: every picture made and sent
    let mut warm = Costs::default();
    frame(&mut warm);
    let first = warm.gather + warm.draw;
    let m = s.view_map();
    let at = (m[0] * W as f32 / 2.0 + m[4], m[3] * H as f32 / 2.0 + m[5]);
    let t = Instant::now();
    s.pointer(event(Phase::Down, at));
    let mut ends = t.elapsed();
    frame(&mut warm);
    let mut c = Costs::default();
    for k in 1..=FRAMES {
        let t = Instant::now();
        for i in 1..=samples {
            let far = step * ((k - 1) as f32 + i as f32 / samples as f32);
            let time = ((k - 1) * samples + i) as f64 / (60 * samples) as f64;
            s.pointer(PointerEvent { time, ..event(Phase::Move, (at.0 + far, at.1 + far / 2.0)) });
        }
        c.input += t.elapsed();
        let t = Instant::now();
        let _ = s.transform_gizmo();
        c.gizmo += t.elapsed();
        frame(&mut c);
    }
    let t = Instant::now();
    s.pointer(PointerEvent { time: 1.0, ..event(Phase::Up, (at.0 + step * FRAMES as f32, at.1)) });
    ends += t.elapsed();
    let mut still = Costs::default();
    frame(&mut still);
    still.draw = Duration::ZERO;
    for _ in 0..FRAMES {
        frame(&mut still);
    }
    let n = FRAMES as u32;
    Costs {
        input: c.input / n,
        gizmo: c.gizmo / n,
        gather: c.gather / n,
        draw: c.draw / n,
        encode: c.encode / n,
        writes: c.writes / FRAMES,
        laid: c.laid / FRAMES as f64,
        binds: c.binds,
        still: still.draw / n,
        first,
        ends,
    }
}

/// The costs of dragging an SVG of `sets` · 3 shapes (after a run warming the code and pictures).
fn measured(sets: u32, gpu: Option<&Gpu>) -> Costs {
    let s = session(sets);
    let _ = drag(&s, gpu);
    let c = drag(&s, gpu);
    println!(
        "dragging an SVG of {} shapes over three painted 1920×1080 rows, per frame: {:.2} ms (the move {:.2}, the \
         gizmo {:.2}, gathering {:.2}, sending and drawing {:.2} of which {:.2} making the \
         commands; {} texture writes, {} bindings made; {:.1} canvases of pixels laid); a still frame drawn in {:.2} ms",
        sets * 3,
        c.total().as_secs_f64() * 1e3,
        c.input.as_secs_f64() * 1e3,
        c.gizmo.as_secs_f64() * 1e3,
        c.gather.as_secs_f64() * 1e3,
        c.draw.as_secs_f64() * 1e3,
        c.encode.as_secs_f64() * 1e3,
        c.writes,
        c.binds,
        c.laid,
        c.still.as_secs_f64() * 1e3,
    );
    c
}

pub(super) fn gpu() -> Option<Gpu> {
    Gpu::headless().map_err(|e| eprintln!("drawn without a GPU: {e}")).ok()
}

/// Dragging an SVG lays each of its shapes only where it reaches and the rows under it as one kept
/// picture: a frame lays a few canvases of pixels however many shapes move (each shape laid over
/// the whole canvas, it laid hundreds), and keeps well within a frame. Before, on the PC that
/// measured it: 240 shapes took 70 ms a frame, laying over 240 canvases.
#[test]
fn dragging_an_svg_keeps_each_frame_quick() {
    crate::timed_tries::in_three_tries(|| {
        let gpu = gpu();
        let small = measured(4, gpu.as_ref());
        let large = measured(80, gpu.as_ref());
        if gpu.is_none() {
            return;
        }
        assert!(small.laid < 2.0, "{small:?}");
        assert!(large.laid < 8.0, "{large:?}");
        assert!(large.total() < Duration::from_millis(40), "{large:?}");
        // the processor's side of a frame: no picture's tiles gone through again for where it is
        // painted or whether it changed, no binding made again. Before, on the PC that measured it: 240
        // shapes took 4.3 ms a frame making the commands, a binding made for each shape.
        assert_eq!(large.binds, 0, "{large:?}");
        assert!(large.encode < Duration::from_micros(3000), "{large:?}");
    });
}
