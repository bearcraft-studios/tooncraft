//! A row followed by others in the transform hierarchy, dragged with the transform tool through the
//! app's own frames on the GPU: every frame of the drag, and those after it, show what a fresh
//! session drawing the same project shows (no dots left where the rows were, no part cut off),
//! whatever the followers hold: pixels, vector shapes, a group of layers, a layer bent by its rig
//! (those on a real device skipped where there is none).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Arc;

use tooncraft_engine::bones::{self, Bone, Bones};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{self, Effect, EffectKind};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{self, KeyValue};
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{Gpu, Renderer, wgpu};

use crate::Session;
use crate::editor::Tool;
use crate::editor::hierarchy::HierarchyDrop;
use crate::touch::{Phase, PointerEvent, PointerKind};

const SIDE: u32 = 256;

/// What the row following the dragged one holds.
#[derive(Clone, Copy, Debug)]
enum Follower {
    Pixels,
    Vector,
    Group,
    Rigged,
}

/// A square of `side` at (`x`, `y`) in `rgb`, on a picture of the canvas's size.
fn square(x: i32, y: i32, side: u32, rgb: [u8; 3]) -> Raster {
    let mut r = Raster::new(SIDE, SIDE);
    r.paste(x, y, side, side, &[rgb[0], rgb[1], rgb[2], 255].repeat((side * side) as usize));
    r
}

/// The follower's drawing layers: its content at 150..210 across, 60..120 down (reaching the
/// canvas's right edge once moved), with stripes so that a part cut off shows.
fn follower_layers(p: &mut Project, kind: Follower) -> Vec<DrawingLayer> {
    let mut striped = Raster::new(SIDE, SIDE);
    for k in 0..6 {
        let shade = if k % 2 == 0 { [200, 30, 30] } else { [30, 30, 200] };
        striped.paste(150 + 10 * k, 60, 10, 60, &[shade[0], shade[1], shade[2], 255].repeat(600));
    }
    match kind {
        Follower::Pixels => {
            let mut l = p.new_drawing_layer("Pixels");
            l.pixels = striped;
            vec![l]
        }
        Follower::Vector => {
            let mut l = p.new_vector_layer("Vector");
            let quad = |x0: f32, x1: f32, colour: u32| {
                let pts = vec![Vec2::new(x0, 60.0), Vec2::new(x1, 60.0), Vec2::new(x1, 120.0), Vec2::new(x0, 120.0)];
                VectorShape::filled(&[pts], Rgba::from_rgb_hex(colour))
            };
            l.vector =
                Some(VectorArt { shapes: vec![quad(150.0, 180.0, 0xC81E1E), quad(180.0, 210.0, 0x1E1EC8)].into() });
            l.redraw();
            vec![l]
        }
        Follower::Group => {
            let mut g = p.new_layer_group("Group");
            g.transform.pivot = Some(Vec2::new(180.0, 90.0));
            let mut a = p.new_drawing_layer("In group");
            a.pixels = striped;
            a.depth = 1;
            vec![g, a]
        }
        Follower::Rigged => {
            let mut fx = Effect::new(p.new_id(), effects::BONES);
            let mut bone = Bone::new("B1", bones::NONE, Vec2::new(150.0, 90.0));
            bone.length = 60.0;
            fx.kind = EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() });
            let channel = fx.keyframes.channel_mut(&bones::channel(bones::ROTATION, 0), keyframes::FLOAT);
            channel.expect("a rotation channel").set(0, KeyValue::Float(-0.2), &Easing::default());
            let mut l = p.new_drawing_layer("Rigged");
            l.pixels = striped;
            l.effects.push(fx);
            vec![l]
        }
    }
}

/// The project: "Parent" (a square at 40..100) followed by "Child" (see [`follower_layers`]).
fn project(kind: Follower) -> Project {
    let mut p = Project::new("parent drag", SIDE, SIDE, 24);
    p.scenes[0].layers[0].name = "Parent".into();
    p.scenes[0].layers[0].drawings[0].layers[0].pixels = square(40, 40, 60, [20, 160, 20]);
    let mut child = p.new_animation_layer("Child");
    let mut d = p.new_drawing(1, 1);
    d.layers = follower_layers(&mut p, kind);
    child.drawings = vec![d];
    p.scenes[0].layers.insert(0, child);
    p
}

/// A session on `p` in a window twice the canvas's size, shown at 100 % about its middle (no
/// pictures drawn sharper than the page's own pixels).
fn session_on(p: Project) -> Arc<Session> {
    let s = Session::new();
    s.with(|st| st.editor.open(p, &EditState::default()));
    let side = SIDE as f32 * 2.0;
    s.set_viewport(side, side, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.with(|st| {
        let k = 1.0 / st.editor.view().zoom();
        st.editor.gesture(Vec2::new(side / 2.0, side / 2.0), Vec2::ZERO, k, 0.0);
    });
    s
}

fn target(gpu: &Gpu) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: SIDE * 2, height: SIDE * 2, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// One frame of `s` drawn with `r` as the app draws it: the page's pixels.
fn canvas(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture) -> Vec<u8> {
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let commands = s.render(r, &gpu.device, &gpu.queue, &view, (SIDE * 2, SIDE * 2));
    let done = gpu.queue.submit([commands]);
    let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(done), timeout: None });
    r.read_canvas(gpu).expect("the page composited")
}

/// Frames of `s` with `r` until nothing more is on its way (pictures drawn by its workers shown,
/// at most two seconds), and one more: the page's pixels.
fn settled(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture) -> Vec<u8> {
    let began = std::time::Instant::now();
    canvas(s, gpu, r, out);
    while s.wants_frames() && began.elapsed() < std::time::Duration::from_secs(2) {
        std::thread::sleep(std::time::Duration::from_millis(8));
        canvas(s, gpu, r, out);
    }
    canvas(s, gpu, r, out)
}

/// The page as a fresh session (a renderer of its own) draws `s`'s project as it stands now, once
/// settled: on the same frame and row, with the same tool in hand (a brush shows the layers
/// without their effects, the transform tool with them), so both show the same effects.
fn fresh(s: &Session, gpu: &Gpu) -> Vec<u8> {
    let (p, frame, row, tool, fx) = s.with(|st| {
        let e = &st.editor;
        (e.project.clone(), e.frame(), e.selected_layer(), e.tool(), e.effects_shown())
    });
    let f = session_on(p);
    f.with(|st| {
        let e = &mut st.editor;
        e.go_to_frame(frame);
        e.select_layer(row);
        e.pick_tool(tool);
        assert_eq!(e.effects_shown(), fx, "the fresh session shows effects as the one dragging does");
    });
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(gpu);
    settled(&f, gpu, &mut r, &out)
}

/// Two pages compared: how many pixels differ by more than a few levels, the most any channel
/// differs, and the box round those pixels (`[x0, y0, x1, y1]`, empty when none).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Differ(usize, u8, [u32; 4]);

fn differ(a: &[u8], b: &[u8]) -> Differ {
    let px = |v: &[u8]| v.as_chunks::<4>().0.to_vec();
    let (a, b) = (px(a), px(b));
    let mut n = 0;
    let mut most = 0;
    let mut r = [u32::MAX, u32::MAX, 0, 0];
    for (i, (p, q)) in a.iter().zip(&b).enumerate() {
        let d = p.iter().zip(q.iter()).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        most = most.max(d);
        if d > 3 {
            n += 1;
            let (x, y) = ((i as u32) % SIDE, (i as u32) / SIDE);
            r = [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)];
        }
    }
    Differ(n, most, if n == 0 { [0; 4] } else { r })
}

/// With `TC_PARENT_DRAG_PNG` set to a folder: the two pages of a frame that differ, kept there.
fn keep_pngs(name: &str, shown: &[u8], fresh: &[u8]) {
    let Some(dir) = std::env::var_os("TC_PARENT_DRAG_PNG") else { return };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    for (what, px) in [("shown", shown), ("fresh", fresh)] {
        if let Some(png) = tooncraft_engine::projfile::png::encode(SIDE, SIDE, px) {
            let _ = std::fs::write(dir.join(format!("{name}-{what}.png")), png);
        }
    }
}

fn event(phase: Phase, at: Vec2, time: f64) -> PointerEvent {
    PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Mouse,
        x: at.x,
        y: at.y,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time,
    }
}

/// Drags "Parent" (its content's middle) by `by` canvas pixels in `moves` moves, a frame drawn
/// after each and after the lift: for each frame, its pixels differing from a fresh session's.
fn drag(kind: Follower, gpu: &Gpu, by: Vec2, moves: usize) -> Vec<Differ> {
    let s = session_on(project(kind));
    s.with(|st| {
        let e = &mut st.editor;
        let id = |e: &crate::editor::Editor, name: &str| {
            e.clip().unwrap().layers.iter().find(|r| r.name == name).unwrap().id
        };
        let (parent, child) = (id(e, "Parent"), id(e, "Child"));
        assert!(e.hierarchy_drop(parent, HierarchyDrop::Root));
        assert!(e.hierarchy_drop(child, HierarchyDrop::Into { id: parent }));
        let row = e.clip().unwrap().layers.iter().position(|r| r.id == parent).unwrap();
        e.select_layer(row);
        e.tap_tool(Tool::Pointer);
        e.set_transform_snapping(false);
    });
    let m = s.view_map();
    let screen = |p: Vec2| Vec2::new(m[0] * p.x + m[2] * p.y + m[4], m[1] * p.x + m[3] * p.y + m[5]);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(gpu);
    let mut seen = Vec::new();
    let name = format!("{kind:?}-{}-{}", by.x, by.y);
    let compare = |s: &Session, shown: Vec<u8>, seen: &mut Vec<Differ>| {
        let want = fresh(s, gpu);
        let d = differ(&shown, &want);
        if d.0 > 0 {
            keep_pngs(&format!("{name}-f{}", seen.len()), &shown, &want);
        }
        seen.push(d);
    };
    // the page settled before the drag (as the app's frames leave it)
    let first = settled(&s, gpu, &mut r, &out);
    compare(&s, first, &mut seen);
    let from = Vec2::new(70.0, 70.0);
    let _ = s.pointer(event(Phase::Down, screen(from), 0.0));
    for i in 1..=moves {
        let at = from + by * (i as f32 / moves as f32);
        let _ = s.pointer(event(Phase::Move, screen(at), i as f64 / 60.0));
        let _ = s.transform_gizmo();
        let shown = canvas(&s, gpu, &mut r, &out);
        compare(&s, shown, &mut seen);
    }
    let _ = s.pointer(event(Phase::Up, screen(from + by), moves as f64 / 60.0 + 0.1));
    for _ in 0..2 {
        let shown = canvas(&s, gpu, &mut r, &out);
        compare(&s, shown, &mut seen);
    }
    let last = settled(&s, gpu, &mut r, &out);
    compare(&s, last, &mut seen);
    seen
}

#[test]
fn a_parent_dragged_by_the_transform_tool_shows_its_followers_whole_and_leaves_nothing_behind() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let mut trouble = Vec::new();
    for kind in [Follower::Pixels, Follower::Vector, Follower::Group, Follower::Rigged] {
        // right, so the follower crosses the canvas's right edge, then back left past where it began
        for by in [Vec2::new(70.0, 20.0), Vec2::new(-60.0, -30.0)] {
            let seen = drag(kind, &gpu, by, 8);
            println!("{kind:?} by ({}, {}): pixels off a fresh session's, frame by frame: {seen:?}", by.x, by.y);
            if let Some((i, d)) = seen.iter().enumerate().find(|(_, d)| d.0 > 0) {
                trouble.push(format!(
                    "{kind:?} by {by:?}: frame {i} has {} pixels off (by {} at most) within {:?}",
                    d.0, d.1, d.2
                ));
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}
