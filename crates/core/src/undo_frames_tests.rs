//! Undo and redo through the app's own frames: every frame after one shows what stays, the
//! pictures it brings back included (those on a real device skipped where there is none).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{Gpu, Renderer, read_texture, wgpu};

use crate::Session;

/// The page of the tester's project.
const PAGE: u32 = 1520;

/// The square under the strokes, `[x0, y0, x1, y1]`.
const SQUARE: [f32; 4] = [680.0, 680.0, 840.0, 840.0];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// A vector layer, its strokes shapes (a pixel brush's look on a vector layer).
    VectorShape,
    /// A vector layer, its strokes lines.
    VectorLine,
    /// A pixel layer.
    Pixel,
}

/// A page with one drawing of one layer of `kind` holding a black square.
fn project(kind: Kind) -> Project {
    let mut p = Project::new("undo", PAGE, PAGE, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    let [x0, y0, x1, y1] = SQUARE;
    d.layers[0] = if kind == Kind::Pixel {
        let mut l = p.new_drawing_layer("Pixels");
        let mut px = Raster::new(PAGE, PAGE);
        let side = (x1 - x0) as u32;
        px.paste(x0 as i32, y0 as i32, side, side, &[0, 0, 0, 255].repeat((side * side) as usize));
        l.pixels = px;
        l.untyped = false;
        l
    } else {
        let mut l = p.new_vector_layer("Vector");
        let pts = vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        l.vector = Some(VectorArt { shapes: vec![VectorShape::filled(&[pts], Rgba::BLACK)].into() });
        l.redraw();
        l
    };
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    p
}

/// A session on `p` in a window `size` pixels, zoomed to `zoom` about its middle, the brush
/// drawing red as `kind`'s strokes are drawn.
fn session(kind: Kind, size: (u32, u32), zoom: f32) -> Arc<Session> {
    let s = Session::new();
    s.with(|st| st.editor.open(project(kind), &EditState::default()));
    s.set_viewport(size.0 as f32, size.1 as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.with(|st| {
        let k = zoom / st.editor.view().zoom();
        st.editor.gesture(Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0), Vec2::ZERO, k, 0.0);
    });
    brush(&s, kind, 12.0);
    s
}

/// The brush of `s` drawing red `size` pixels across as `kind`'s strokes are drawn.
fn brush(s: &Session, kind: Kind, size: f32) {
    let mode = match kind {
        Kind::VectorShape => BrushMode::VectorShape,
        Kind::VectorLine => BrushMode::VectorStroke,
        Kind::Pixel => BrushMode::Pixel,
    };
    assert!(s.open_brush_editor());
    s.with(|st| st.editor.edit_brush(|b| b.working.mode = mode));
    s.close_brush_editor(true);
    s.with(|st| {
        st.editor.set_colour(Rgba::from_rgb_hex(0xff0000));
        st.editor.set_brush_size_px(size);
    });
}

const MB: u64 = 1 << 20;

pub(crate) fn target(gpu: &Gpu, size: (u32, u32)) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// One frame of `s` drawn into `out` as the app draws it, read back.
pub(crate) fn frame(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture, size: (u32, u32)) -> Vec<u8> {
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let commands = s.render(r, &gpu.device, &gpu.queue, &view, size);
    let done = gpu.queue.submit([commands]);
    let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(done), timeout: None });
    read_texture(gpu, out, size.0, size.1).unwrap()
}

/// The pixel of `px` (a target `size` wide) where canvas point `x`, `y` shows.
pub(crate) fn at(s: &Session, px: &[u8], size: (u32, u32), x: f32, y: f32) -> [u8; 4] {
    let m = s.view_map();
    let (sx, sy) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    let i = ((sy as u32 * size.0 + sx as u32) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

pub(crate) fn dark(p: [u8; 4]) -> bool {
    p[0] < 70 && p[1] < 70 && p[2] < 70
}

pub(crate) fn red(p: [u8; 4]) -> bool {
    p[0] > 170 && p[1] < 90 && p[2] < 90
}

/// A red stroke across the square at canvas height `y`.
fn stroke(s: &Session, y: f32) {
    let m = s.view_map();
    let screen = |x: f32, y: f32| Vec2::new(m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    s.with(|st| assert!(st.editor.stroke_begin(screen(700.0, y), 1.0)));
    for i in 1..=30 {
        s.with(|st| st.editor.stroke_to(screen(700.0 + 4.0 * i as f32, y), 1.0));
    }
    s.with(|st| st.editor.stroke_end());
}

/// Frames until `s` settles (at most 20 s), a display's frame apart.
fn settle(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture, size: (u32, u32)) {
    let began = Instant::now();
    loop {
        let _ = frame(s, gpu, r, out, size);
        if !s.wants_frames() && !tooncraft_engine::unpack::unpacking() || began.elapsed() > Duration::from_secs(20) {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let _ = frame(s, gpu, r, out, size);
}

/// What the frames after an undo showed.
#[derive(Debug, Default)]
struct After {
    frames: usize,
    /// Frames without the square or the first stroke (both stay).
    blank: usize,
    /// The time from the undo to the last such frame (ms).
    blank_ms: f64,
    /// Whether the stroke undone was gone once the frames settled.
    undone: bool,
}

/// `kind` at `zoom`: four strokes over the square, then (with `away`) the app sent out of sight
/// and four more; then two undos, each followed by frames as a display draws them (the first at
/// once) for at least half a second and until the frames settle.
fn undo_frames(gpu: &Gpu, kind: Kind, zoom: f32, away: bool) -> Vec<After> {
    let size = (512, 512);
    let s = session(kind, size, zoom);
    // (the tester's phone's memory, as its log told it, and the renderer's budgets from it)
    s.set_memory(3658 * MB, 1677 * MB, 512 * MB);
    let folder = std::env::temp_dir().join(format!("tooncraft-undo-frames-{}", std::process::id()));
    s.set_undo_folder(folder.to_string_lossy().into_owned());
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    r.set_budgets(s.with(|st| st.memory.gpu_budgets()));
    let out = target(gpu, size);
    settle(&s, gpu, &mut r, &out, size);
    let ys = [700.0, 712.0, 724.0, 736.0, 748.0, 760.0, 772.0, 784.0];
    for &y in &ys[..4] {
        stroke(&s, y);
        settle(&s, gpu, &mut r, &out, size);
    }
    if away {
        let _ = s.trim_memory(crate::OUT_OF_SIGHT);
        let _ = r.trim();
        for &y in &ys[4..] {
            stroke(&s, y);
            settle(&s, gpu, &mut r, &out, size);
        }
    }
    let drawn = if away { 8 } else { 4 };
    let mut out_list = Vec::new();
    for k in 0..2 {
        let undone_y = ys[drawn - 1 - k];
        assert!(s.undo());
        let began = Instant::now();
        let mut a = After::default();
        loop {
            let px = frame(&s, gpu, &mut r, &out, size);
            a.frames += 1;
            let square = dark(at(&s, &px, size, 690.0, 830.0));
            let first = red(at(&s, &px, size, 760.0, 700.0));
            if !square || !first {
                a.blank += 1;
                a.blank_ms = began.elapsed().as_secs_f64() * 1000.0;
            }
            a.undone = !red(at(&s, &px, size, 760.0, undone_y));
            let settled = !s.wants_frames() && !tooncraft_engine::unpack::unpacking();
            if (settled && began.elapsed() > Duration::from_millis(500)) || began.elapsed() > Duration::from_secs(20) {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        out_list.push(a);
    }
    let _ = std::fs::remove_dir_all(&folder);
    out_list
}

/// A tester's canvas showed nothing for two seconds after every undo (a low-end phone). Each
/// layer kind at fit, 100 % and 200 %, with and without the app having been out of sight before
/// the last strokes: no frame after an undo lacks the square or the first stroke, and the stroke
/// undone is gone once the frames settle.
#[test]
fn no_frame_after_an_undo_lacks_what_stays() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let mut trouble = Vec::new();
    for kind in [Kind::VectorShape, Kind::VectorLine, Kind::Pixel] {
        for zoom in [0.3, 1.0, 2.0] {
            for away in [false, true] {
                for (k, a) in undo_frames(&gpu, kind, zoom, away).iter().enumerate() {
                    eprintln!(
                        "{kind:?} at {zoom}{}, undo {}: {} frames, {} blank (the last {:.0} ms on), undone {}",
                        if away { ", after out of sight" } else { "" },
                        k + 1,
                        a.frames,
                        a.blank,
                        a.blank_ms,
                        a.undone
                    );
                    if a.blank > 0 || !a.undone {
                        trouble.push(format!("{kind:?} at {zoom} (away {away}), undo {}: {a:?}", k + 1));
                    }
                }
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}

/// Where the layer drawn on lies.
#[derive(Clone, Copy, Debug)]
enum Moved {
    /// Where it was made.
    Not,
    /// The layer itself moved this far right (left when less than 0).
    Layer(f32),
    /// Its row in a group of rows moved this far right.
    Row(f32),
}

impl Moved {
    fn x(self) -> f32 {
        match self {
            Moved::Not => 0.0,
            Moved::Layer(x) | Moved::Row(x) => x,
        }
    }
}

/// A clear page `w` × `h` of one drawing of one layer of `kind`, it or its row `moved`; the row's
/// index.
fn clear_project(kind: Kind, w: u32, h: u32, moved: Moved) -> (Project, usize) {
    let mut p = Project::new("edge", w, h, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    d.layers[0] = if kind == Kind::Pixel {
        let mut l = p.new_drawing_layer("Pixels");
        l.untyped = false;
        l
    } else {
        p.new_vector_layer("Vector")
    };
    if let Moved::Layer(x) = moved {
        d.layers[0].transform.position = Vec2::new(x, 0.0);
    }
    row.drawings = vec![d];
    let at = if let Moved::Row(x) = moved {
        let mut group = p.new_row_group("Group");
        group.transform.position = Vec2::new(x, 0.0);
        row.depth = 1;
        p.scenes[0].layers = vec![group, row];
        p.scenes[0].settle_groups();
        1
    } else {
        p.scenes[0].layers = vec![row];
        0
    };
    (p, at)
}

/// A tester's strokes drawn on past a page's right edge stopped short of it, 13 canvas pixels
/// inside it on a 1520 × 1520 page (a layer moved left with the transform tool before). Each layer
/// kind on that page and on a portrait one, the layer where it was made, moved 30 and 400 (more
/// than a quarter page) to the left, and its row moved 400 left in a group: a stroke from inside the
/// page to 300 past its right edge keeps what lies past the edge (a quarter page past the page is
/// kept wherever the layer lies) and the canvas shows it there.
#[test]
fn a_stroke_past_the_pages_right_edge_is_kept_and_shown_there() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let mut trouble = Vec::new();
    for (w, h) in [(PAGE, PAGE), (1080, 1920)] {
        for kind in [Kind::VectorShape, Kind::VectorLine, Kind::Pixel] {
            for moved in [Moved::Not, Moved::Layer(-30.0), Moved::Layer(-400.0), Moved::Row(-400.0)] {
                let s = Session::new();
                let (p, row) = clear_project(kind, w, h, moved);
                s.with(|st| {
                    st.editor.open(p, &EditState::default());
                    st.editor.select_layer(row);
                });
                s.set_viewport(size.0 as f32, size.1 as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
                // (zoomed out to half the fit: the surround past the right edge in sight)
                s.with(|st| st.editor.gesture(Vec2::new(256.0, 256.0), Vec2::ZERO, 0.5, 0.0));
                brush(&s, kind, 40.0);
                let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
                let out = target(&gpu, size);
                settle(&s, &gpu, &mut r, &out, size);
                let (wf, y) = (w as f32, h as f32 / 2.0);
                let m = s.view_map();
                let screen = |x: f32, y: f32| Vec2::new(m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
                s.with(|st| assert!(st.editor.stroke_begin(screen(wf - 200.0, y), 1.0)));
                for i in 1..=50 {
                    s.with(|st| st.editor.stroke_to(screen(wf - 200.0 + 10.0 * i as f32, y), 1.0));
                }
                s.with(|st| st.editor.stroke_end());
                settle(&s, &gpu, &mut r, &out, size);
                let (layers, bounds, kept, notice) = s.with(|st| {
                    let notice = st.editor.take_timed_notice().map(|(t, _)| t.into_owned());
                    let d = &st.editor.project.scenes[0].layers[row].drawings[0];
                    let l = &d.layers[0];
                    (d.layers.len(), l.pixels.content_bounds(), l.vector.as_ref().map(|a| a.bounds()), notice)
                });
                let px = frame(&s, &gpu, &mut r, &out, size);
                let shown: Vec<bool> = [wf - 100.0, wf - 10.0, wf + 10.0, wf + 150.0, wf + 250.0]
                    .iter()
                    .map(|&x| red(at(&s, &px, size, x, y)))
                    .collect();
                eprintln!(
                    "{kind:?} on {w}×{h}, {moved:?}: picture to x {} (shapes {kept:?}); shown red at page edge -100, -10, +10, +150, +250: {shown:?}",
                    bounds.x1
                );
                // (the stroke ends 300 past the edge in the page's space, 20 more with the brush's
                // round end, kept as far as a quarter page past it, 270 on the portrait page: in the
                // layer's space that less the move; one layer, the one drawn on, and no notice)
                let kept_to = wf + 320.0f32.min(wf / 4.0) - 10.0 - moved.x();
                if (bounds.x1 as f32) < kept_to || shown.iter().any(|s| !s) || layers != 1 || notice.is_some() {
                    trouble.push(format!(
                        "{kind:?} on {w}×{h}, {moved:?}: to x {}, shown {shown:?}, {layers} layers, notice {notice:?}",
                        bounds.x1
                    ));
                }
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}

/// How long the modelled slow phone takes to draw a vector layer's picture from its shapes.
const SLOW_DRAW: Duration = Duration::from_millis(300);

/// A vector layer's picture as a project file's opening leaves it (drawn from its shapes when
/// first shown, and again whenever it was let go of), drawn as slowly as a low-end phone draws one
/// of many shapes; the draws counted in `draws`.
fn slow_drawn(art: VectorArt, draws: Arc<std::sync::atomic::AtomicUsize>) -> Raster {
    let draw = Arc::new(move |w, h| {
        draws.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::thread::sleep(SLOW_DRAW);
        art.render_reaching(w, h)
    });
    Raster::drawn(PAGE, PAGE, false, None, draw)
}

/// What the frames after an undo bringing back a picture still to draw showed.
#[derive(Debug)]
struct Redrawn {
    undo_ms: f64,
    frames: usize,
    /// Frames without the square.
    lacking: usize,
    /// Frames still showing the stroke undone.
    stroked: usize,
    slowest_ms: f64,
    /// When the first frame after the undo was drawn (ms after the undo).
    first_ms: f64,
    /// How often the picture was drawn again after the undo.
    redrawn: usize,
    /// How many pictures the app (all its sessions together) let go of meanwhile.
    let_go: usize,
    /// The longest the session kept a touch (or any other call) waiting while the frames were
    /// drawn (ms).
    held_ms: f64,
}

/// The tester's case modelled at `zoom`: a vector layer read from a file, drawn on, the app sent out
/// of sight (the pictures and the renderer's spare textures let go of) and, with `drawn_between`,
/// back on the screen with frames drawn; then the stroke undone, and frames drawn as a display
/// draws them until the picture brought back is drawn again and the frames settle.
fn undo_to_a_picture_still_to_draw(gpu: &Gpu, zoom: f32, drawn_between: bool) -> Redrawn {
    let size = (512, 512);
    let s = session(Kind::VectorShape, size, zoom);
    let draws = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    s.with(|st| {
        let l = &mut st.editor.project.scenes[0].layers[0].drawings[0].layers[0];
        let art = l.vector.clone().unwrap();
        l.pixels = slow_drawn(art, draws.clone());
    });
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(gpu, size);
    settle(&s, gpu, &mut r, &out, size);
    assert!(dark(at(&s, &frame(&s, gpu, &mut r, &out, size), size, 690.0, 830.0)), "the square shows once drawn");
    stroke(&s, 760.0);
    settle(&s, gpu, &mut r, &out, size);
    assert!(red(at(&s, &frame(&s, gpu, &mut r, &out, size), size, 760.0, 760.0)), "the stroke shows");
    // out of sight: every unpacked picture let go of (the one before the stroke is drawn again
    // when next wanted)
    let _ = s.trim_memory(crate::OUT_OF_SIGHT);
    let _ = r.trim();
    if drawn_between {
        settle(&s, gpu, &mut r, &out, size);
    }
    let drawn_before = draws.load(std::sync::atomic::Ordering::Relaxed);
    let gone_before = tooncraft_engine::unpack::let_go_count();
    let began = Instant::now();
    assert!(s.undo());
    let undo_ms = began.elapsed().as_secs_f64() * 1000.0;
    let (mut frames, mut lacking, mut stroked, mut slowest_ms, mut first_ms) = (0, 0, 0, 0.0f64, None);
    let drawing = std::sync::atomic::AtomicBool::new(true);
    let held_ms = std::thread::scope(|scope| {
        // a touch now and then while the frames are drawn: how long the session keeps it waiting
        let toucher = scope.spawn(|| {
            let mut longest = Duration::ZERO;
            while drawing.load(std::sync::atomic::Ordering::Relaxed) {
                let t = Instant::now();
                let _ = s.view_map();
                longest = longest.max(t.elapsed());
                std::thread::sleep(Duration::from_millis(2));
            }
            longest.as_secs_f64() * 1000.0
        });
        loop {
            let t = Instant::now();
            let px = frame(&s, gpu, &mut r, &out, size);
            slowest_ms = slowest_ms.max(t.elapsed().as_secs_f64() * 1000.0);
            first_ms.get_or_insert(began.elapsed().as_secs_f64() * 1000.0);
            frames += 1;
            if !dark(at(&s, &px, size, 690.0, 830.0)) {
                lacking += 1;
            }
            if red(at(&s, &px, size, 760.0, 760.0)) {
                stroked += 1;
            }
            let settled = !s.wants_frames() && !tooncraft_engine::unpack::unpacking();
            if (settled && began.elapsed() > SLOW_DRAW * 2) || began.elapsed() > Duration::from_secs(10) {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        drawing.store(false, std::sync::atomic::Ordering::Relaxed);
        toucher.join().unwrap()
    });
    let redrawn = draws.load(std::sync::atomic::Ordering::Relaxed) - drawn_before;
    let let_go = (tooncraft_engine::unpack::let_go_count() - gone_before) as usize;
    let first_ms = first_ms.unwrap_or(0.0);
    Redrawn { undo_ms, frames, lacking, stroked, slowest_ms, first_ms, redrawn, let_go, held_ms }
}

/// The tester's case modelled (a low-end phone's canvas showed nothing for two seconds after each
/// undo): the picture an undo brings back is drawn again from its shapes, taking 300 ms. At 100 %
/// and at 200 % (the layer drawn sharp), undone once back on the screen with frames drawn (as the
/// tester did) and straight after the renderer let go of what it keeps (no frame between): the
/// undo itself is quick; the first frame after it waits for the drawing (once, 300 ms) and from it
/// on every frame shows the picture brought back, the square there and the stroke undone gone
/// (none shows the layer's last picture meanwhile); the picture is drawn again once; and the
/// session is let go of while it is drawn, so that no touch waits for it.
///
/// The memory unpacked pictures are held in is the whole app's: a test beside this one letting go of
/// them all, as an app out of sight does, takes this one's too, which is then drawn once more for
/// each time (twice at most: more often is trouble whoever let go of it).
#[test]
fn an_undo_bringing_back_a_picture_still_to_draw_shows_it_from_the_first_frame() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    crate::timed_tries::in_three_tries(|| {
        let mut trouble = Vec::new();
        for (zoom, drawn_between) in [(1.0, true), (1.0, false), (2.0, true), (2.0, false)] {
            let a = undo_to_a_picture_still_to_draw(&gpu, zoom, drawn_between);
            let case = if drawn_between { "frames drawn between" } else { "no frame between" };
            eprintln!(
                "at {zoom}, {case}: undo {:.1} ms; {} frames after it, the first {:.0} ms on, {} without the square, {} \
                 with the stroke undone, the slowest {:.1} ms; the picture drawn again {} times, {} pictures let go of \
                 meanwhile; a touch kept waiting {:.1} ms at most",
                a.undo_ms, a.frames, a.first_ms, a.lacking, a.stroked, a.slowest_ms, a.redrawn, a.let_go, a.held_ms
            );
            let draw_ms = SLOW_DRAW.as_secs_f64() * 1000.0;
            if a.redrawn == 0
                || a.redrawn > 1 + a.let_go.min(2)
                || a.lacking > 0
                || a.stroked > 0
                || a.undo_ms >= 100.0
                || a.slowest_ms >= draw_ms + 200.0
                || a.held_ms >= 100.0
            {
                trouble.push(format!("at {zoom}, {case}: {a:?}"));
            }
        }
        assert!(trouble.is_empty(), "{trouble:#?}");
    });
}
