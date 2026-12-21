//! A filled shape shows whole on the canvas however its layer is moved, scaled and turned, frames
//! gone to and back, pictures let go of and the view zoomed: one renderer kept through all of it
//! shows what a new one does, and every point well inside the shape its colour (skipped where there
//! is no GPU). A tester's character had its filled mouth cut to a wedge with straight edges.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::{Drawing, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{Budgets, Gpu, Renderer, budgets_for, read_texture, wgpu};

use crate::Session;
use crate::editor::{Tool, TransformField};
use crate::touch::{Phase, PointerEvent, PointerKind};

// (a phone upright, as the tester's: a page on its side fits at about 0.56)
const SIZE: (u32, u32) = (1080, 2392);

/// A mouth drawn by hand: a bowl whose ends cross where it was closed.
fn bowl() -> Vec<Vec2> {
    let round = [
        (690.0, 470.0),
        (760.0, 492.0),
        (900.0, 500.0),
        (1050.0, 488.0),
        (1180.0, 462.0),
        (1120.0, 540.0),
        (1040.0, 655.0),
        (965.0, 735.0),
        (890.0, 760.0),
        (815.0, 730.0),
        (750.0, 650.0),
        (712.0, 560.0),
        (700.0, 455.0),
        (725.0, 478.0),
    ];
    round.iter().map(|&(x, y)| Vec2::new(x, y)).collect()
}

/// Points well inside `outline` (a way off its edge).
fn inside(outline: &[Vec2]) -> Vec<Vec2> {
    let edge = |p: Vec2| {
        (0..outline.len())
            .map(|i| {
                let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
            })
            .fold(f32::INFINITY, f32::min)
    };
    let winding = |p: Vec2| {
        (0..outline.len())
            .map(|i| {
                let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
                let side = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
                i32::from(a.y <= p.y && b.y > p.y && side > 0.0) - i32::from(a.y > p.y && b.y <= p.y && side < 0.0)
            })
            .sum::<i32>()
    };
    let grid = (440..780).step_by(12).flat_map(|y| (680..1200).step_by(12).map(move |x| Vec2::new(x as f32, y as f32)));
    grid.filter(|p| winding(*p) != 0 && edge(*p) > 14.0).collect()
}

/// A drawing over `len` frames from `start`: a pixel layer (a hand, or with `painted` the mouth),
/// the limbs and the mouth.
fn character(p: &mut Project, start: u32, len: u32, painted: bool) -> Drawing {
    let mut d = p.new_drawing(start, len);
    let shape = |pts: Vec<Vec2>| VectorShape::filled(&[pts], Rgba::BLACK);
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32| {
        shape(vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)])
    };
    let limbs = [quad(800.0, 790.0, 815.0, 960.0), quad(980.0, 790.0, 995.0, 960.0), quad(840.0, 200.0, 855.0, 380.0)];
    let mouth = VectorArt { shapes: vec![shape(bowl())].into() };
    let hand = VectorArt { shapes: vec![quad(430.0, 640.0, 520.0, 700.0)].into() };
    d.layers[0].pixels = if painted { mouth.render(1920, 1080) } else { hand.render(1920, 1080) };
    for (name, art) in [("Limbs", VectorArt { shapes: limbs.to_vec().into() }), ("Mouth", mouth)] {
        if painted && name == "Mouth" {
            continue;
        }
        let mut l = p.new_vector_layer(name);
        l.vector = Some(art);
        l.redraw();
        d.layers.push(l);
    }
    d
}

struct Stage {
    s: Arc<Session>,
    gpu: Gpu,
    out: wgpu::Texture,
    mouth: usize,
    painted: bool,
}

impl Stage {
    fn new(painted: bool) -> Option<Stage> {
        // (WGPU_BACKEND=gl: on OpenGL, as a phone without a usable Vulkan draws)
        let gl = std::env::var("WGPU_BACKEND").is_ok_and(|b| b == "gl");
        let made = if gl { Gpu::headless_on(wgpu::Backends::GL) } else { Gpu::headless() };
        let gpu = match made {
            Ok(g) => {
                let info = g.adapter.get_info();
                eprintln!("looked at on {:?} ({})", info.backend, info.name);
                g
            }
            Err(e) => {
                eprintln!("skipped: {e}");
                return None;
            }
        };
        let mut p = Project::new("mouth", 1920, 1080, 24);
        let mut row = p.new_animation_layer("Layer 2");
        row.drawings = vec![character(&mut p, 1, 1, painted), character(&mut p, 2, 3, painted)];
        p.scenes[0].layers = vec![row];
        let s = Session::new();
        s.with(|st| st.editor.open(p, &EditState::default()));
        s.set_viewport(SIZE.0 as f32, SIZE.1 as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.fit();
        s.tap_tool(Tool::Pointer);
        let out = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test target"),
            size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Some(Stage { s, gpu, out, mouth: if painted { 0 } else { 2 }, painted })
    }

    fn frame(&self, r: &mut Renderer) {
        let view = self.out.create_view(&wgpu::TextureViewDescriptor::default());
        let commands = self.s.render(r, &self.gpu.device, &self.gpu.queue, &view, SIZE);
        let done = self.gpu.queue.submit([commands]);
        let _ = self.gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(done), timeout: None });
    }

    fn settled(&self, r: &mut Renderer) -> Vec<u8> {
        self.frame(r);
        let began = Instant::now();
        while self.s.wants_frames() || tooncraft_engine::unpack::unpacking() {
            assert!(began.elapsed() < Duration::from_secs(60), "settled within a minute");
            std::thread::sleep(Duration::from_millis(4));
            self.frame(r);
        }
        self.frame(r);
        self.frame(r);
        read_texture(&self.gpu, &self.out, SIZE.0, SIZE.1).unwrap()
    }

    /// Where the mouth's layer puts its own pixels on the screen.
    fn placed(&self) -> Affine {
        let frame = self.s.with(|st| st.editor.frame());
        self.s.with(|st| {
            let clip = st.editor.clip().unwrap();
            let row = &clip.layers[0];
            let d = &row.drawings[row.drawing_at(frame).unwrap()];
            let local = i64::from(frame) - i64::from(d.start);
            d.layers[self.mouth].matrix_at(local, 24, true).then(st.editor.view().to_screen())
        })
    }

    /// How many of the points well inside the mouth in sight don't show its colour, and of how many.
    fn missing(&self, px: &[u8], points: &[Vec2]) -> (usize, usize) {
        let m = self.placed();
        let seen: Vec<bool> = points
            .iter()
            .map(|p| m.apply(*p))
            .filter(|p| p.x >= 1.0 && p.y >= 1.0 && p.x < SIZE.0 as f32 - 1.0 && p.y < SIZE.1 as f32 - 1.0)
            .map(|p| px[((p.y as u32 * SIZE.0 + p.x as u32) * 4) as usize] < 60)
            .collect();
        (seen.iter().filter(|dark| !**dark).count(), seen.len())
    }

    fn drag(&self, from: (f32, f32), by: (f32, f32), r: &mut Renderer) {
        let at = |phase, x, y| {
            self.s.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 0.5,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            })
        };
        at(Phase::Down, from.0, from.1);
        for i in 1..=4 {
            let k = i as f32 / 4.0;
            at(Phase::Move, from.0 + by.0 * k, from.1 + by.1 * k);
            self.frame(r);
        }
        at(Phase::Up, from.0 + by.0, from.1 + by.1);
    }
}

/// `steps` steps taken at random from `seed`, each looked at once settled: those that showed the
/// mouth cut or otherwise than a new renderer does.
fn walk(stage: &Stage, seed: u32, steps: usize) -> Vec<String> {
    let mut seed = seed;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    let new = || Renderer::new(&stage.gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let (s, points, mut kept, mut wrong) = (&stage.s, inside(&bowl()), new(), Vec::new());
    assert!(points.len() > 100, "{} points inside", points.len());
    let px = stage.settled(&mut kept);
    assert_eq!(stage.missing(&px, &points).0, 0, "whole as it is opened");
    let (mut looked, mut last, mut budgets) = (0, String::new(), budgets_for(None, None));
    kept.set_budgets(budgets);
    for step in 0..steps {
        let layer = if next(4) == 0 { next(3) } else { stage.mouth as u32 };
        let layers = s.with(|st| st.editor.clip().unwrap().layers[0].drawings[0].layers.len()) as u32;
        s.select_drawing_layer(layer.min(layers - 1));
        let what = match next(16) {
            0 | 1 => {
                let m = stage.placed().apply(Vec2::new(900.0, 600.0));
                let by = (next(300) as f32 - 150.0, next(300) as f32 - 150.0);
                stage.drag((m.x, m.y), by, &mut kept);
                format!("dragged by {by:?}")
            }
            2 | 3 => {
                let k = 0.4 + next(160) as f32 / 100.0;
                s.set_transform_field(TransformField::ScaleX, k);
                stage.frame(&mut kept);
                s.set_transform_field(TransformField::ScaleY, k);
                format!("scaled to {k}")
            }
            4 => {
                let turn = next(120) as f32 - 60.0;
                s.set_transform_field(TransformField::Rotation, turn);
                format!("turned to {turn}")
            }
            5 => format!("undo {}", s.undo()),
            6 => format!("redo {}", s.redo()),
            7 => {
                let k = 0.6 + next(90) as f32 / 100.0;
                let middle = Vec2::new(SIZE.0 as f32 / 2.0, SIZE.1 as f32 / 2.0);
                s.with(|st| {
                    let zoom = st.editor.view().zoom();
                    let k = if zoom * k > 3.0 || zoom * k < 0.2 { 0.5 / zoom } else { k };
                    st.editor.gesture(middle, Vec2::new(0.0, 0.0), k, 0.0);
                });
                "zoomed".to_owned()
            }
            8 => {
                kept.trim();
                "the renderer trimmed".to_owned()
            }
            9 => format!("{} bytes of pictures let go of", tooncraft_engine::unpack::let_go_all()),
            11 => {
                // (shown for a few frames: the ghosts' layers pass through the kept renderer)
                s.set_onion_skin(true);
                for _ in 0..3 {
                    stage.frame(&mut kept);
                }
                s.set_onion_skin(false);
                "onion skin shown".to_owned()
            }
            12 if stage.painted => {
                // the pixels selected and moved (lifted), or the selection let go of
                if s.has_selection() && next(2) == 0 {
                    s.clear_selection();
                    "selection let go of".to_owned()
                } else {
                    s.with(|st| st.editor.select_layer_contents());
                    let m = stage.placed().apply(Vec2::new(900.0, 600.0));
                    let by = (next(300) as f32 - 150.0, next(300) as f32 - 150.0);
                    stage.drag((m.x, m.y), by, &mut kept);
                    format!("selection dragged by {by:?}")
                }
            }
            13 => {
                s.play_pause();
                for _ in 0..8 {
                    std::thread::sleep(Duration::from_millis(30));
                    s.tick();
                    stage.frame(&mut kept);
                }
                s.play_pause();
                "played".to_owned()
            }
            14 => {
                // (tiny: the frame laid in turns, the composite made smaller)
                let tiny = Budgets { layers: 1 << 18, unshown: 0, nested: 0, composite: 6 << 20 };
                let b = if next(2) == 0 { tiny } else { budgets_for(None, None) };
                kept.set_budgets(b);
                budgets = b;
                format!("budgets {b:?}")
            }
            15 => {
                let (total, free) = if next(2) == 0 { (3 << 30, 150 << 20) } else { (8 << 30, 4 << 30) };
                s.set_memory(total, free, 0);
                format!("memory {total} with {free} free")
            }
            _ => {
                let to = 1 + next(4);
                s.go_to_frame(to);
                format!("frame {to}")
            }
        };
        // (some steps follow each other with no more than a frame between)
        stage.frame(&mut kept);
        if next(3) == 0 {
            last = what;
            continue;
        }
        let px = stage.settled(&mut kept);
        // (a new one with the same budgets: a smaller composite shows edges otherwise)
        let mut other = new();
        other.set_budgets(budgets);
        let fresh = stage.settled(&mut other);
        looked += 1;
        let (gone, of) = stage.missing(&px, &points);
        let (gone_new, _) = stage.missing(&fresh, &points);
        // (more than an edge laid a part of a pixel off)
        let off: Vec<usize> = (0..px.len() / 4).filter(|i| px[i * 4].abs_diff(fresh[i * 4]) > 140).collect();
        let w = SIZE.0 as usize;
        // (a block of them, not a line one pixel wide: the page's edge rounds otherwise in a
        // composite kept larger than the page)
        let mut is_off = vec![false; px.len() / 4];
        off.iter().for_each(|&i| is_off[i] = true);
        let solid =
            |i: usize| is_off.get(i + 1).copied().unwrap_or(false) && is_off.get(i + w).copied().unwrap_or(false);
        let differ = off.iter().filter(|&&i| solid(i)).count();
        let span = off.iter().fold((usize::MAX, usize::MAX, 0, 0), |(x0, y0, x1, y1), i| {
            (x0.min(i % w), y0.min(i / w), x1.max(i % w), y1.max(i / w))
        });
        // (a pixel layer's pixels are moved themselves, not its transform: only the new renderer tells)
        let cut = !stage.painted && (gone > 0 || gone_new > 0);
        if cut || differ > 20 {
            let zoom = s.with(|st| st.editor.view().zoom());
            let m = stage.placed();
            wrong.push(format!(
                "step {step}: {what} (after {last}), layer {layer}, zoom {zoom:.2}: {gone} of {of} points gone \
                 ({gone_new} with a new renderer), {differ} pixels differ within {span:?}; mouth at {m:?}"
            ));
        }
        last = what;
    }
    eprintln!("{looked} looked at, {} wrong", wrong.len());
    wrong
}

#[test]
fn a_filled_mouth_shows_whole_however_its_layer_is_transformed() {
    let mut wrong = Vec::new();
    for painted in [false, true] {
        for seed in [3, 11, 29, 47, 83, 101] {
            let Some(stage) = Stage::new(painted) else { return };
            let found = walk(&stage, seed, 120);
            wrong.extend(found.into_iter().map(|w| format!("painted {painted}, seed {seed}, {w}")));
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
}
