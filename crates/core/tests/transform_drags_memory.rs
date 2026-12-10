//! The transform tool on a phone short of memory (a tester's: 3.6 GB, 0.8 GB free, the app meant
//! to take 512 MB, which leaves 29 MB for unpacked pictures), whatever it holds: a pixel layer, a
//! symbol, shapes, a path, a group, a layer bent by a rig (its own or its group's), lifted pixels,
//! a layer among hundreds. Each moved, scaled, turned and its pivot dragged, as the canvas takes a
//! finger's events, the timeline asking for its cells' pictures as it does: no event holds the
//! interface's thread, and no step unpacks pictures again and again. (Drawn on a GPU, as the
//! canvas is; skipped where there is none.)
//!
//! Its own test binary: the budget of memory for unpacked pictures is the process's.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::time::{Duration, Instant};

use tooncraft_core::pictures::PictureKey;
use tooncraft_core::touch::{Phase, PointerKind};
use tooncraft_core::{PointerSample, SelectionMode, Session, Tool, TransformAction};
use tooncraft_engine::bones::{self, Bone, Bones};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{self, Effect, EffectKind};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{self, KeyValue};
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::projfile::{self, EditState};
use tooncraft_engine::raster::{self, Raster};
use tooncraft_engine::unpack;
use tooncraft_engine::vector::VectorShape;
use tooncraft_engine::vector::path_layer::PathArt;
use tooncraft_gpu::{Gpu, Renderer, wgpu};

const MB: u64 = 1 << 20;
/// The tester's phone: all its memory, what was free as the app started, and the app's share.
const TOTAL: u64 = 3642 * MB;
const FREE: u64 = 813 * MB;
const APP: u64 = 512 * MB;
/// Its screen (pixels) and how many of them make an interface unit.
const SCREEN: (u32, u32) = (720, 1604);
const DENSITY: f32 = 1.75;
const CANVAS: (u32, u32) = (1080, 1080);
const FRAMES: u32 = 50;
/// Rows of a whole picture each under the layer in hand: with it, more than the budget holds.
const BACK: u32 = 7;
/// The longest any one event may hold the interface's thread.
const MOST: Duration = Duration::from_millis(250);
/// The most pictures one step may unpack: never once a tile, nor the layer's own picture once a
/// move. (The symbol's scene, its parts' pictures past the 29 MB with the rows under them, unpacks
/// 37 to 41 over a drag of 23 moves: the frames drawn and the timeline's cell pictures made again
/// as the layer moves read the parts, which the budget lets go of in turn. Its box read again at
/// every move, before, it unpacked 81 to 88.)
const MOST_UNPACKED: u64 = 60;
/// Rows and layers in each for the scene of many layers.
const MANY_ROWS: u32 = 24;
const MANY_LAYERS: u32 = 12;
/// The heavy scene's rows of a drawing a frame, the shapes on each and their points.
const HEAVY_ROWS: u32 = 2;
const HEAVY_SHAPES: u32 = 60;
const HEAVY_POINTS: u32 = 120;

/// A picture of the canvas's size, a disc of whole tiles on it placed and coloured by `seed`
/// (every tile's pixels its own); `whole`: every tile painted.
fn painted(seed: u32, whole: bool) -> Raster {
    let (w, h) = CANVAS;
    let mut r = Raster::new(w, h);
    let (cx, cy) = (w as f32 * (0.4 + 0.002 * (seed % 100) as f32), h as f32 * (0.45 + 0.001 * (seed % 97) as f32));
    let radius = h as f32 * 0.3;
    let (cols, rows) = r.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            let (x, y) = ((tx * 64 + 32) as f32, (ty * 64 + 32) as f32);
            if !whole && ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() > radius {
                continue;
            }
            paint_tile(&mut r, tx, ty, seed);
        }
    }
    r.drop_clear_tiles();
    r
}

fn paint_tile(r: &mut Raster, tx: u32, ty: u32, seed: u32) {
    let Some(t) = r.tile_mut(tx, ty) else { return };
    let (a, b) = ((seed * 47 + tx * 13) as u8, (seed * 91 + ty * 29) as u8);
    for (i, px) in t.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *px = [a, b, (i % 251) as u8, 255];
    }
}

/// A picture of the canvas's size with a patch of 3 × 3 tiles painted, placed by `seed`.
fn patch(seed: u32) -> Raster {
    let mut r = Raster::new(CANVAS.0, CANVAS.1);
    let (cols, rows) = r.grid();
    let (x0, y0) = (2 + seed * 5 % (cols - 6), 2 + seed * 7 % (rows - 6));
    for ty in y0..y0 + 3 {
        for tx in x0..x0 + 3 {
            paint_tile(&mut r, tx, ty, seed);
        }
    }
    r
}

/// What the transform tool has in hand.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// A pixel layer.
    Pixels,
    /// A symbol layer, a rig's part (a clip of three rows), two more parts on the row under it.
    Symbol,
    /// A layer of shapes.
    Shapes,
    /// A path layer.
    Path,
    /// A group of two pixel layers.
    Group,
    /// A pixel layer bent by its own rig of bones (a bone turned by a key).
    OwnRig,
    /// A pixel layer in a group whose rig of bones bends it.
    GroupRig,
    /// That group, its rig bending the two layers in it.
    RigGroup,
    /// A rectangle selected on a pixel layer, its pixels lifted.
    Selection,
    /// A pixel layer among [`MANY_ROWS`] × [`MANY_LAYERS`] others.
    Many,
    /// A layer of shapes in a scene of [`HEAVY_ROWS`] rows of a drawing a frame, each of a vector
    /// layer of [`HEAVY_SHAPES`] shapes of [`HEAVY_POINTS`] points (as strokes of vector brushes
    /// leave them).
    Heavy,
}

/// What the finger takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Move,
    Scale,
    Rotate,
    Pivot,
}

/// A symbol layer showing a new clip of three rows of a picture each, turned about `pivot`.
fn part(p: &mut Project, name: &str, seed: u32, pivot: Vec2) -> DrawingLayer {
    let mut rows = Vec::new();
    for k in 0..3 {
        let mut row = p.new_animation_layer("Part");
        let mut d = p.new_drawing(1, FRAMES);
        d.layers[0].pixels = painted(seed + 31 * k, false);
        row.drawings = vec![d];
        rows.push(row);
    }
    let clip = p.new_symbol(name, CANVAS, 24, rows);
    p.new_symbol_layer(name, clip, pivot)
}

/// A ring of 48 points about (`cx`, `cy`).
fn ring(cx: f32, cy: f32, r: f32) -> Vec<Vec2> {
    (0..48)
        .map(|i| i as f32 * std::f32::consts::TAU / 48.0)
        .map(|a| Vec2::new(cx + r * a.cos(), cy + r * a.sin()))
        .collect()
}

/// A rig of one bone across the canvas's middle, turned by a key.
fn rig(p: &mut Project) -> Effect {
    let mut fx = Effect::new(p.new_id(), effects::BONES);
    let mut bone = Bone::new("B1", bones::NONE, Vec2::new(300.0, 540.0));
    bone.length = 480.0;
    fx.kind = EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() });
    fx.keyframes.channel_mut(&bones::channel(bones::ROTATION, 0), keyframes::FLOAT).unwrap().set(
        0,
        KeyValue::Float(-0.3),
        &Easing::default(),
    );
    fx
}

/// The scene: the layer in hand on the top row, over [`BACK`] rows of a whole picture each (or
/// many rows of many layers), every drawing held all through; which of the top drawing's layers
/// is in hand.
fn project(held: Held) -> (Project, u32) {
    let mut p = Project::new("drags", CANVAS.0, CANVAS.1, 24);
    let mut top = p.new_animation_layer("In hand");
    let mut d = p.new_drawing(1, FRAMES);
    let mut rows = Vec::new();
    let mut chosen = 0;
    let colour = Rgba { r: 0.8, g: 0.2, b: 0.3, a: 1.0 };
    match held {
        Held::Pixels | Held::Selection => d.layers[0].pixels = painted(500, false),
        Held::Symbol => {
            d.layers = vec![part(&mut p, "Arm", 500, Vec2::new(540.0, 540.0))];
            let mut others = p.new_animation_layer("Parts");
            let mut od = p.new_drawing(1, FRAMES);
            od.layers = vec![
                part(&mut p, "Leg", 620, Vec2::new(500.0, 560.0)),
                part(&mut p, "Head", 740, Vec2::new(560.0, 500.0)),
            ];
            others.drawings = vec![od];
            rows.push(others);
        }
        Held::Shapes | Held::Heavy => {
            let mut l = p.new_vector_layer("Shapes");
            if let Some(art) = l.vector.as_mut() {
                for k in 0..40 {
                    let k = k as f32;
                    art.shapes.push(VectorShape::filled(&[ring(300.0 + 12.0 * k, 400.0 + 6.0 * k, 90.0)], colour));
                }
            }
            l.redraw();
            d.layers = vec![l];
        }
        Held::Path => {
            let shape = VectorShape::filled(&[ring(540.0, 500.0, 260.0)], colour);
            d.layers = vec![p.new_path_layer("Path", PathArt { shape, ..PathArt::default() })];
        }
        Held::Group | Held::GroupRig | Held::RigGroup => {
            let mut g = p.new_layer_group("Group");
            g.transform.pivot = Some(Vec2::new(540.0, 540.0));
            let mut a = p.new_drawing_layer("A");
            a.pixels = painted(510, false);
            a.depth = 1;
            let mut b = p.new_drawing_layer("B");
            b.pixels = painted(530, false);
            b.depth = 1;
            if held != Held::Group {
                g.effects.push(rig(&mut p));
            }
            if held == Held::GroupRig {
                chosen = 1;
            }
            d.layers = vec![g, a, b];
        }
        Held::OwnRig => {
            d.layers[0].pixels = painted(500, false);
            let fx = rig(&mut p);
            d.layers[0].effects.push(fx);
        }
        Held::Many => {
            d.layers[0].pixels = painted(500, false);
            for r in 0..MANY_ROWS {
                let mut row = p.new_animation_layer(&format!("Many {r}"));
                let mut md = p.new_drawing(1, FRAMES);
                md.layers = (0..MANY_LAYERS)
                    .map(|k| {
                        let mut l = p.new_drawing_layer(&format!("Part {r}.{k}"));
                        l.pixels = patch(r * MANY_LAYERS + k);
                        l
                    })
                    .collect();
                row.drawings = vec![md];
                rows.push(row);
            }
        }
    }
    if held == Held::Heavy {
        for r in 0..HEAVY_ROWS {
            let mut row = p.new_animation_layer(&format!("Strokes {r}"));
            row.drawings = (0..FRAMES)
                .map(|f| {
                    let mut d = p.new_drawing(f + 1, 1);
                    let mut l = p.new_vector_layer("Strokes");
                    if let Some(art) = l.vector.as_mut() {
                        for k in 0..HEAVY_SHAPES {
                            let (cx, cy) = (100.0 + (k * 13 % 880) as f32, 100.0 + (k * 29 % 880) as f32);
                            let outline: Vec<Vec2> = (0..HEAVY_POINTS)
                                .map(|i| i as f32 * std::f32::consts::TAU / HEAVY_POINTS as f32)
                                .map(|a| Vec2::new(cx + (30.0 + f as f32) * a.cos(), cy + 8.0 * a.sin()))
                                .collect();
                            art.shapes.push(VectorShape::filled(&[outline], colour));
                        }
                    }
                    d.layers = vec![l];
                    d
                })
                .collect();
            rows.push(row);
        }
    }
    top.drawings = vec![d];
    rows.insert(0, top);
    if held != Held::Many {
        for k in 0..BACK {
            let mut row = p.new_animation_layer(&format!("Back {k}"));
            let mut d = p.new_drawing(1, FRAMES);
            d.layers[0].pixels = painted(k, true);
            row.drawings = vec![d];
            rows.push(row);
        }
    }
    p.scenes[0].layers = rows;
    (p, chosen)
}

/// Waits (60 s at most) until the current frame's pictures are all there to draw it whole.
fn wait_for_frame(s: &Session) -> bool {
    let started = Instant::now();
    while !s.frame_pictures_ready() {
        if started.elapsed() > Duration::from_secs(60) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}

/// The phone's screen drawn by a session, within the phone's budgets on the GPU.
struct Screen {
    renderer: Renderer,
    target: wgpu::Texture,
}

impl Screen {
    fn new(gpu: &Gpu) -> Screen {
        let (w, h) = SCREEN;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screen"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut renderer = Renderer::new(&gpu.device, format);
        renderer.set_budgets(tooncraft_gpu::budgets_for(Some(TOTAL), Some(FREE)));
        Screen { renderer, target }
    }

    /// One frame drawn, as the canvas's thread draws one.
    fn draw(&mut self, gpu: &Gpu, s: &Session) {
        let view = self.target.create_view(&wgpu::TextureViewDescriptor::default());
        let commands = s.render(&mut self.renderer, &gpu.device, &gpu.queue, &view, SCREEN);
        gpu.queue.submit([commands]);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// Drawn until the frame shows everything (100 draws at most).
    fn settle(&mut self, gpu: &Gpu, s: &Session) {
        for _ in 0..100 {
            assert!(wait_for_frame(s));
            self.draw(gpu, s);
            if s.frame_drawn_whole() && s.frame_pictures_ready() {
                break;
            }
        }
    }
}

/// What a step of the gesture took: its slowest call, and the pictures unpacked and let go of
/// during it.
#[derive(Debug)]
struct Step {
    what: &'static str,
    slowest: Duration,
    total: Duration,
    unpacked: u64,
    let_go: u64,
}

/// A step under way: its calls timed, the pictures unpacked and let go of counted from its start.
struct Timed {
    step: Step,
    counts: (u64, u64),
}

impl Timed {
    fn begin(what: &'static str) -> Timed {
        let counts = (raster::unpacked_count(), unpack::let_go_count());
        Timed { step: Step { what, slowest: Duration::ZERO, total: Duration::ZERO, unpacked: 0, let_go: 0 }, counts }
    }

    /// `call` run and timed.
    fn call<T>(&mut self, call: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let out = call();
        let took = t.elapsed();
        self.step.slowest = self.step.slowest.max(took);
        self.step.total += took;
        out
    }

    fn end(mut self, steps: &mut Vec<Step>) {
        self.step.unpacked = raster::unpacked_count() - self.counts.0;
        self.step.let_go = unpack::let_go_count() - self.counts.1;
        steps.push(self.step);
    }
}

fn finger(s: &Session, id: u64, phase: Phase, at: (f32, f32)) {
    let _ = s.pointer_now(id, phase, PointerKind::Touch, at.0, at.1, 1.0, 0.0, 0.0, 0.0, 0.0);
}

fn moved(s: &Session, id: u64, at: (f32, f32)) {
    let sample = PointerSample { x: at.0, y: at.1, pressure: 1.0, radius: 0.0, tilt: 0.0, orientation: 0.0, ago: 0.0 };
    s.pointer_moves(id, PointerKind::Touch, vec![sample]);
}

/// What the interface asks for as it draws a frame while the finger moves: the transform tool's
/// box, the timeline (its cells' pictures asked for where they changed, and those made taken).
fn interface_frame(s: &Session, versions: &mut Vec<(u64, u64)>) {
    let _ = s.transform_gizmo();
    let _ = s.transform_values();
    let tl = s.timeline();
    for (i, row) in tl.rows.iter().enumerate().take(4) {
        for cell in &row.cells {
            if !versions.contains(&(cell.id, cell.version)) {
                versions.push((cell.id, cell.version));
                s.want_picture(PictureKey::Drawing { row: i as u32, drawing: cell.id, frame: 0 }, cell.version);
            }
        }
    }
    let _ = s.take_pictures();
}

/// Screen pixels of interface point `p`.
fn px(p: tooncraft_core::GizmoPoint) -> (f32, f32) {
    (p.x * DENSITY, p.y * DENSITY)
}

/// The scene with `held` in hand opened on the phone, the transform tool taken up with pivot
/// editing on, then `grab` dragged: what each step took.
fn dragged(gpu: &Gpu, held: Held, grab: Grab) -> Vec<Step> {
    let dir = std::env::temp_dir().join(format!("tooncraft-drags-{}-{held:?}-{grab:?}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Drags.tsproj");
    let (p, chosen) = project(held);
    std::fs::write(&path, projfile::write(&p, &EditState::default(), 1_700_000_000).unwrap()).unwrap();
    drop(p);

    let s = Session::new();
    s.set_memory(TOTAL, FREE, APP);
    s.set_viewport(SCREEN.0 as f32, SCREEN.1 as f32, DENSITY, 0.0, 0.0, 0.0, 0.0);
    s.set_undo_folder(dir.join("undo").to_string_lossy().into_owned());
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    let mut screen = Screen::new(gpu);
    s.go_to_frame(FRAMES - 1);
    s.select_layer(0);
    s.select_drawing_layer(chosen);
    screen.settle(gpu, &s);
    let mut versions = Vec::new();
    interface_frame(&s, &mut versions);

    let mut steps = Vec::new();
    if held == Held::Selection {
        // a rectangle over the middle of the layer's disc
        let mut t = Timed::begin("the rectangle selected");
        t.call(|| s.tap_tool(Tool::Selection));
        t.call(|| s.set_selection_mode(SelectionMode::Rectangle));
        let (x0, y0) = (SCREEN.0 as f32 * 0.35, SCREEN.1 as f32 * 0.42);
        t.call(|| finger(&s, 9, Phase::Down, (x0, y0)));
        for i in 1..=10 {
            t.call(|| moved(&s, 9, (x0 + 18.0 * i as f32, y0 + 14.0 * i as f32)));
            screen.draw(gpu, &s);
        }
        t.call(|| finger(&s, 9, Phase::Up, (x0 + 180.0, y0 + 140.0)));
        t.end(&mut steps);
        screen.settle(gpu, &s);
    }
    let mut t = Timed::begin("the tool taken up");
    t.call(|| s.tap_tool(Tool::Pointer));
    if !s.transform_options().pivot_editing {
        t.call(|| s.transform_action(TransformAction::TogglePivotEditing));
    }
    t.call(|| interface_frame(&s, &mut versions));
    t.end(&mut steps);
    screen.settle(gpu, &s);
    let Some(gizmo) = s.transform_gizmo() else {
        // (the rectangle's moves may wait for a frame the test didn't draw: nothing lifted)
        assert_eq!(held, Held::Selection, "{held:?}: a box round what is in hand");
        println!("{held:?} {grab:?}: nothing lifted, skipped");
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
        return steps;
    };
    let corners: Vec<(f32, f32)> = gizmo.corners.iter().map(|&c| px(c)).collect();
    let (from, step) = match grab {
        // inside the box, off the pivot in its middle
        Grab::Move => {
            let (a, c) = (corners[0], corners[2]);
            ((a.0 + 0.3 * (c.0 - a.0), a.1 + 0.3 * (c.1 - a.1)), (6.0, 3.0))
        }
        Grab::Scale => (px(gizmo.handles[2]), (5.0, 5.0)),
        Grab::Rotate => (px(gizmo.rotation), (9.0, 0.0)),
        Grab::Pivot => match gizmo.pivot {
            Some(p) => (px(p), (6.0, 3.0)),
            // (lifted pixels show no pivot of their own)
            None => {
                drop(s);
                let _ = std::fs::remove_dir_all(&dir);
                return steps;
            }
        },
    };
    let at = |i: u32| (from.0 + step.0 * i as f32, from.1 + step.1 * i as f32);

    let undo_before = s.tool_state().can_undo;
    let mut t = Timed::begin("the press");
    t.call(|| finger(&s, 3, Phase::Down, from));
    std::thread::sleep(Duration::from_millis(30));
    t.call(|| moved(&s, 3, at(1)));
    t.call(|| interface_frame(&s, &mut versions));
    t.end(&mut steps);
    let mut drag = Timed::begin("the drag");
    let mut worst = Duration::ZERO;
    let mut most_unpacked = 0;
    for i in 2..=24 {
        let before = raster::unpacked_count();
        let started = Instant::now();
        std::thread::sleep(Duration::from_millis(4));
        drag.call(|| moved(&s, 3, at(i)));
        drag.call(|| interface_frame(&s, &mut versions));
        if i % 3 == 0 {
            screen.draw(gpu, &s);
        }
        worst = worst.max(started.elapsed());
        most_unpacked = most_unpacked.max(raster::unpacked_count() - before);
    }
    drag.end(&mut steps);
    let mut t = Timed::begin("the lift");
    t.call(|| finger(&s, 3, Phase::Up, at(24)));
    t.call(|| interface_frame(&s, &mut versions));
    t.end(&mut steps);
    screen.settle(gpu, &s);
    let mut t = Timed::begin("the frame after");
    t.call(|| interface_frame(&s, &mut versions));
    t.end(&mut steps);
    println!(
        "{held:?} {grab:?}: a move with its frame at most {:.1} ms and {most_unpacked} pictures unpacked; \
         {} MB of pictures unpacked of {} MB",
        worst.as_secs_f64() * 1000.0,
        unpack::held_bytes() / MB,
        unpack::limit() / MB,
    );
    let after = s.transform_gizmo();
    // (lifted pixels wait to be dropped: a step only then)
    if held != Held::Selection {
        assert!(!undo_before && s.tool_state().can_undo, "{held:?} {grab:?}: the drag is a step to undo");
    }
    assert!(after.is_some(), "{held:?} {grab:?}: still a box round what is in hand");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    steps
}

/// Everything the transform tool takes, moved, scaled, turned and its pivot dragged on the phone:
/// every event of each gesture is taken in at once, and no step unpacks pictures over and over.
#[test]
fn every_transform_on_a_phone_short_of_memory_holds_no_event() {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let only = std::env::var("DRAGS_ONLY").ok();
    let mut trouble = Vec::new();
    for held in [
        Held::Pixels,
        Held::Symbol,
        Held::Shapes,
        Held::Path,
        Held::Group,
        Held::OwnRig,
        Held::GroupRig,
        Held::RigGroup,
        Held::Selection,
        Held::Many,
        Held::Heavy,
    ] {
        if only.as_deref().is_some_and(|o| !format!("{held:?}").eq_ignore_ascii_case(o)) {
            continue;
        }
        for grab in [Grab::Move, Grab::Scale, Grab::Rotate, Grab::Pivot] {
            let steps = dragged(&gpu, held, grab);
            for st in &steps {
                println!(
                    "  {:<24} slowest call {:>9.2} ms, all {:>9.2} ms, {:>4} pictures unpacked, {:>4} let go of",
                    st.what,
                    st.slowest.as_secs_f64() * 1000.0,
                    st.total.as_secs_f64() * 1000.0,
                    st.unpacked,
                    st.let_go
                );
                if st.slowest >= MOST || st.unpacked > MOST_UNPACKED {
                    trouble.push(format!(
                        "{held:?} {grab:?}, {}: {:?}, {} pictures unpacked",
                        st.what, st.slowest, st.unpacked
                    ));
                }
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}
