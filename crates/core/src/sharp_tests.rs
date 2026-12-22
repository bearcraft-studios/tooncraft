//! Vector layers past 100 % through the app's own frames: sharp once their pictures come, no frame
//! waiting for them, and the export as before (those on a real device skipped where there is none).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::export::frames::At;
use tooncraft_engine::export::render::{Antialiasing, Resampling};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{Gpu, Renderer, read_texture, wgpu};

use crate::Session;

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, colour: u32) -> VectorShape {
    let pts = vec![Vec2 { x: x0, y: y0 }, Vec2 { x: x1, y: y0 }, Vec2 { x: x1, y: y1 }, Vec2 { x: x0, y: y1 }];
    VectorShape::filled(&[pts], Rgba::from_rgb_hex(colour))
}

/// A `canvas` project of one drawing with a vector layer of each of `quads` (`[x0, y0, x1, y1]`,
/// colour).
fn vector_project(canvas: (u32, u32), quads: &[([f32; 4], u32)]) -> Project {
    let mut p = Project::new("sharp", canvas.0, canvas.1, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    d.layers = quads
        .iter()
        .enumerate()
        .map(|(i, &([x0, y0, x1, y1], colour))| {
            let mut l = p.new_vector_layer(&format!("Vector {i}"));
            l.vector = Some(VectorArt { shapes: vec![quad(x0, y0, x1, y1, colour)].into() });
            l.redraw();
            l
        })
        .collect();
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    p
}

/// A session on `p` in a window `size` pixels, zoomed to `zoom` about its middle.
pub(crate) fn session_at(p: Project, size: (u32, u32), zoom: f32) -> Arc<Session> {
    let s = Session::new();
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(size.0 as f32, size.1 as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.with(|st| {
        let k = zoom / st.editor.view().zoom();
        st.editor.gesture(Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0), Vec2::ZERO, k, 0.0);
    });
    s
}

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

/// One frame of `s` drawn into `out` as the app draws it, the GPU waited for: how long it took.
pub(crate) fn frame(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture, size: (u32, u32)) -> Duration {
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let started = Instant::now();
    let commands = s.render(r, &gpu.device, &gpu.queue, &view, size);
    let done = gpu.queue.submit([commands]);
    let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(done), timeout: None });
    started.elapsed()
}

/// What a frame did: its time (told, never judged by), the tiles of sharp pictures it sent, the
/// layer textures it made, those of sharp pictures no longer shown left to let go of after it, the
/// bytes it sent and the pixels its composites laid.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cost {
    took: Duration,
    tiles: usize,
    made: u64,
    to_go: usize,
    sent: u64,
    laid: u64,
}

/// [`frame`], and what it did.
fn costed(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture, size: (u32, u32)) -> Cost {
    let made = r.textures_made();
    let took = frame(s, gpu, r, out, size);
    let work = r.work();
    Cost {
        took,
        tiles: r.sharp_tiles_sent(),
        made: r.textures_made() - made,
        to_go: r.sharp_textures_to_go(),
        sent: work.sent,
        laid: work.laid,
    }
}

/// Frames of `s` until its sharp pictures are drawn and shown, a display's frame apart: what each
/// did.
pub(crate) fn until_settled(
    s: &Session,
    gpu: &Gpu,
    r: &mut Renderer,
    out: &wgpu::Texture,
    size: (u32, u32),
) -> Vec<Cost> {
    until_settled_noted(s, gpu, r, out, size).0
}

/// As [`until_settled`], with each frame noted: its time (ms), `s` while sharp pictures are still
/// being sent after it, `*` for each layer texture it made.
fn until_settled_noted(
    s: &Session,
    gpu: &Gpu,
    r: &mut Renderer,
    out: &wgpu::Texture,
    size: (u32, u32),
) -> (Vec<Cost>, String) {
    let mut times = Vec::new();
    let mut notes = Vec::new();
    let mut one = |r: &mut Renderer| {
        let t = costed(s, gpu, r, out, size);
        let sending = if r.sharp_sending() { "s" } else { "" };
        let made = "*".repeat(t.made as usize);
        notes.push(format!("{:.1}{sending}{made}", t.took.as_secs_f64() * 1000.0));
        times.push(t);
    };
    one(r);
    let began = Instant::now();
    while s.wants_frames() && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(8));
        one(r);
    }
    assert!(!s.wants_frames(), "settled within 20 s");
    assert!(!r.sharp_sending(), "the frames stopped with sharp pictures still to send");
    // (and one more: the pictures sent last frame shown)
    one(r);
    (times, notes.join(" "))
}

/// How many pixels of row `y` within `xs` are part way between the paper and the ink.
fn ramp(px: &[u8], width: u32, y: u32, xs: std::ops::Range<u32>) -> usize {
    xs.filter(|x| (8..=247).contains(&px[((y * width + x) * 4) as usize])).count()
}

#[test]
fn a_vector_layer_at_400_percent_shows_sharp_through_the_apps_frames() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let p = vector_project((256, 256), &[([100.3, 90.0, 150.3, 170.0], 0x000000)]);
    let s = session_at(p, size, 4.0);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    // where the left edge shows: canvas x 100.3, rows of y 110 to 150
    let m = s.view_map();
    assert!((m[0] - 4.0).abs() < 1e-3 && m[1] == 0.0, "the view at 400 %: {m:?}");
    let x = (m[0] * 100.3 + m[4]) as u32;
    let rows: Vec<u32> = [110.0, 130.0, 150.0].iter().map(|y| (m[3] * y + m[5]) as u32).collect();
    let xs = x - 12..x + 12;
    frame(&s, &gpu, &mut r, &out, size);
    let before = read_texture(&gpu, &out, size.0, size.1).unwrap();
    let times = until_settled(&s, &gpu, &mut r, &out, size);
    let after = read_texture(&gpu, &out, size.0, size.1).unwrap();
    for &y in &rows {
        let (b, a) = (ramp(&before, size.0, y, xs.clone()), ramp(&after, size.0, y, xs.clone()));
        eprintln!("row {y}: ramp {b} px at first, {a} px settled ({} frames)", times.len());
        assert!(b >= 4, "the first frame shows the canvas's pixel ({b})");
        assert!(a <= 2, "settled: {a} px of ramp");
        let first = |px: &[u8]| xs.clone().find(|x| px[((y * size.0 + x) * 4) as usize] < 128).unwrap();
        assert!(first(&before).abs_diff(first(&after)) <= 2, "the edge where it was");
    }
}

/// Judged by what each frame does, not by the clock (its times are told): none waits for the sharp
/// pictures to be drawn, and none sends, makes or lets go of more than a share of their textures.
#[test]
fn twenty_vector_layers_at_400_percent_never_hold_a_frame_up() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let (canvas, size) = ((1920, 1080), (2560, 1600));
    let quads: Vec<([f32; 4], u32)> = (0..20)
        .map(|i| {
            let (x, y) = (700.0 + 13.7 * i as f32, 400.0 + 9.3 * i as f32);
            ([x, y, x + 300.5, y + 200.25], 0x101010 * (i % 15 + 1))
        })
        .collect();
    let s = session_at(vector_project(canvas, &quads), size, 1.0);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    // the canvas shown before, its pictures sent (as the app has it before a zoom)
    until_settled(&s, &gpu, &mut r, &out, size);
    let mid = Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    // zoomed, the worker drawing the sharp pictures held back: the frames go on without them (one
    // waiting for them would wait until the hold ends by itself, and then show them)
    let hold = s.with(|st| Arc::clone(&st.sharp.hold));
    let held_back = hold.lock();
    s.with(|st| st.editor.gesture(mid, Vec2::ZERO, 4.0, 0.0));
    let waiting: Vec<Cost> = (0..5).map(|_| costed(&s, &gpu, &mut r, &out, size)).collect();
    assert!(s.wants_frames() && !r.sharp_sending(), "a frame waited for the sharp pictures");
    assert!(waiting.iter().all(|c| c.tiles == 0 && c.made == 0 && c.sent == 0), "{waiting:?}");
    drop(held_back);
    let settle = Instant::now();
    let (zoomed, zoomed_notes) = until_settled_noted(&s, &gpu, &mut r, &out, size);
    let settled = settle.elapsed();
    // a pinch of ten frames from there, then resting again
    let mut pinch = Vec::new();
    for _ in 0..10 {
        s.with(|st| st.editor.gesture(mid, Vec2::new(3.0, 2.0), 1.02, 0.0));
        pinch.push(costed(&s, &gpu, &mut r, &out, size));
        std::thread::sleep(Duration::from_millis(8));
    }
    let (rested, rested_notes) = until_settled_noted(&s, &gpu, &mut r, &out, size);
    let held: Vec<Cost> = (0..5).map(|_| costed(&s, &gpu, &mut r, &out, size)).collect();
    // and back to 100 %, the sharp pictures let go of (a few frames' share of their textures each)
    s.with(|st| {
        let k = 1.0 / st.editor.view().zoom();
        st.editor.gesture(mid, Vec2::ZERO, k, 0.0);
    });
    let mut back = until_settled(&s, &gpu, &mut r, &out, size);
    back.extend((0..10).map(|_| costed(&s, &gpu, &mut r, &out, size)));
    let all = [
        ("waiting", &waiting),
        ("zoomed", &zoomed),
        ("pinch", &pinch),
        ("rested", &rested),
        ("held", &held),
        ("back", &back),
    ];
    eprintln!("20 vector layers at 400 %: sharp in {settled:?}");
    for (what, frames) in all {
        let most = |f: fn(&Cost) -> u64| frames.iter().map(f).max().unwrap_or_default();
        eprintln!(
            "{what}: {} frames, the most of any: {:.1} ms, {} tiles, {} KB, {} textures made, {:.2} targets laid",
            frames.len(),
            most(|c| c.took.as_micros() as u64) as f64 / 1e3,
            most(|c| c.tiles as u64),
            most(|c| c.sent) >> 10,
            most(|c| c.made),
            most(|c| c.laid) as f64 / f64::from(size.0 * size.1),
        );
    }
    eprintln!("zoomed frames (ms, s still sending, * a texture made): {zoomed_notes}");
    eprintln!("rested frames: {rested_notes}");
    eprintln!("textures left to let go of, back at 100 %: {:?}", back.iter().map(|c| c.to_go).collect::<Vec<_>>());
    for (what, frames) in all {
        for c in frames {
            // 6 MB of sharp tiles; back at 100 %, at most the layers' own pictures (7.4 MB) once; each layer
            // laid where it reaches (8.7 targets at the most zoomed), not over the whole screen (20)
            assert!(c.tiles <= 384 && c.sent <= 8 << 20, "{what}: {c:?}");
            assert!(c.made <= 20, "{what}: {c:?}");
            assert!(c.laid <= u64::from(size.0 * size.1) * 12, "{what}: {c:?}");
        }
    }
    assert!(zoomed.iter().filter(|c| c.tiles > 0).count() > 1, "sent over frames");
    // nothing changing, nothing is sent, made or laid again
    assert!(held.iter().all(|c| (c.sent, c.made, c.laid) == (0, 0, 0)), "{held:?}");
    assert!(back[0].to_go > 0 && back.last().is_some_and(|c| c.to_go == 0), "all let go of, not in one frame");
    assert!(back.windows(2).all(|w| w[0].to_go.saturating_sub(w[1].to_go) <= 4), "a few a frame");
}

/// A zoom's sharp pictures, handed to the renderer by the frame that finds them drawn and taking
/// more than that frame to send, keep the frames coming until they are all sent and shown: the
/// frames stopped there before, the pictures left half sent (the last ones showing, scaled) until
/// something else asked for a frame, which then sent the rest and showed them all at once.
#[test]
fn a_zooms_sharp_pictures_sent_over_frames_are_shown_before_the_frames_stop() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (1024, 1024);
    let quads: Vec<([f32; 4], u32)> = (0..12)
        .map(|i| {
            let x = 150.3 + 7.0 * i as f32;
            ([x, 140.0, 380.0, 370.0], 0x0a0a0a * (i % 15 + 1))
        })
        .collect();
    let s = session_at(vector_project((512, 512), &quads), size, 1.0);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    until_settled(&s, &gpu, &mut r, &out, size);
    let mid = Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    s.with(|st| st.editor.gesture(mid, Vec2::ZERO, 4.0, 0.0));
    // frames as the app makes them: while the session wants them
    let (mut frames, mut sending) = (0, 0);
    let began = Instant::now();
    loop {
        frame(&s, &gpu, &mut r, &out, size);
        frames += 1;
        sending += usize::from(r.sharp_sending());
        if !s.wants_frames() {
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "settled within 20 s");
        std::thread::sleep(Duration::from_millis(8));
    }
    eprintln!("zoomed to 400 %: {frames} frames, {sending} of them with sharp pictures left to send after them");
    assert!(!r.sharp_sending(), "the frames stopped with sharp pictures still to send");
    assert!(sending >= 2, "sent over more than a frame ({sending})");
    // what shows then is what shows once every picture is sent
    let shown = read_texture(&gpu, &out, size.0, size.1).unwrap();
    for _ in 0..100 {
        frame(&s, &gpu, &mut r, &out, size);
        if !r.sharp_sending() {
            break;
        }
    }
    assert!(read_texture(&gpu, &out, size.0, size.1).unwrap() == shown, "the frames stopped before it showed");
}

#[test]
fn the_export_is_the_same_zoomed_in_with_sharp_pictures_shown() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let s = session_at(vector_project((256, 256), &[([100.3, 90.0, 150.3, 170.0], 0x204080)]), size, 1.0);
    let exported = |s: &Session| {
        let p = s.with(|st| st.editor.project.clone());
        let aa = Antialiasing { passes: 17, always: false };
        crate::export::draw(&p, At { scene: 0, frame: 1 }, p.width, p.height, Resampling::Standard, aa)
    };
    let before = exported(&s);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    s.with(|st| st.editor.gesture(Vec2::new(256.0, 256.0), Vec2::ZERO, 3.0, 0.0));
    until_settled(&s, &gpu, &mut r, &out, size);
    assert!(!s.with(|st| st.sharp.busy()) && !r.sharp_sending());
    assert!(exported(&s) == before);
}

/// A tester's vector drawing scaled down stayed jagged at 100 %: its picture, drawn at the
/// canvas's pixels, was squeezed onto it. Bars 2 pixels wide every 5 scaled to a quarter (finer
/// than the canvas's pixels) show their spread of shades as the squeezed picture's pixels fall,
/// near black to white; once their shapes are drawn through the scaling, as their coverage
/// (between a quarter and a half): a narrow spread.
#[test]
fn a_vector_layer_scaled_down_settles_smooth_at_100_percent_through_the_apps_frames() {
    use tooncraft_engine::transform::Transform;
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let mut p = Project::new("scaled", 256, 256, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    let mut l = p.new_vector_layer("Bars");
    let bars = (0..52).map(|i| quad(5.0 * i as f32, 0.0, 5.0 * i as f32 + 2.0, 256.0, 0x000000)).collect();
    l.vector = Some(VectorArt { shapes: bars });
    l.transform = Transform {
        position: Vec2::new(64.0, 64.0),
        scale: Vec2::new(0.25, 0.25),
        pivot: Some(Vec2::ZERO),
        auto_pivot: false,
        ..Transform::default()
    };
    l.redraw();
    d.layers = vec![l];
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    let s = session_at(p, size, 1.0);
    let m = s.view_map();
    assert!((m[0] - 1.0).abs() < 1e-3 && m[1] == 0.0, "the view at 100 %: {m:?}");
    // the screen's part showing the canvas's 70 to 122 each way (inside the squeezed square)
    let at = |v: f32, e: f32| (v + e).round() as u32;
    let (xs, ys) = (at(70.0, m[4])..at(122.0, m[4]), at(70.0, m[5])..at(122.0, m[5]));
    let spread = |px: &[u8]| {
        let reds =
            ys.clone().flat_map(|y| xs.clone().map(move |x| (y, x))).map(|(y, x)| px[((y * size.0 + x) * 4) as usize]);
        let (lo, hi) = reds.fold((255u8, 0u8), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi - lo
    };
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    frame(&s, &gpu, &mut r, &out, size);
    let before = spread(&read_texture(&gpu, &out, size.0, size.1).unwrap());
    let times = until_settled(&s, &gpu, &mut r, &out, size);
    let after = spread(&read_texture(&gpu, &out, size.0, size.1).unwrap());
    let most = times.iter().map(|t| t.took).max().unwrap_or_default();
    eprintln!(
        "bars at a quarter, 100 %: shades spread {before} levels at first, {after} settled ({} frames, the longest {most:?})",
        times.len()
    );
    assert!(before >= 150, "the first frame shows the squeezed picture ({before})");
    assert!(after <= 100, "settled: {after} levels of spread");
    for t in &times {
        assert!(t.took < Duration::from_millis(20), "a frame took {t:?}");
    }
}

/// Scaled vector layers laid out far from the page still show once their smoother pictures come, at
/// 100 % and zoomed out: those pictures held the page and a page's size past each edge of it and no
/// more, so a layer farther off was gone as soon as its own came.
#[test]
fn scaled_vector_layers_far_from_the_page_still_show_once_settled() {
    use tooncraft_engine::transform::Transform;
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let mut p = Project::new("far", 256, 256, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    // 100 × 100 squares at half size: 50 across at x 900 and, partly a page's size from the page
    // and partly farther, at x 490 (the page ends at 256, a page's size past it at 512)
    for (i, x) in [900.0, 490.0].into_iter().enumerate() {
        let mut l = p.new_vector_layer(&format!("Square {i}"));
        l.vector = Some(VectorArt { shapes: vec![quad(0.0, 0.0, 100.0, 100.0, 0xCC2020)].into() });
        l.transform = Transform {
            position: Vec2::new(x, 100.0),
            scale: Vec2::new(0.5, 0.5),
            pivot: Some(Vec2::ZERO),
            auto_pivot: false,
            ..Transform::default()
        };
        l.redraw();
        d.layers.push(l);
    }
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    let mut cut = Vec::new();
    for zoom in [1.0f32, 0.4] {
        let s = session_at(p.clone(), size, zoom);
        // the plane's (700, 128) in the middle
        s.with(|st| {
            let pan = Vec2::new((128.0 - 700.0) * zoom, 0.0);
            st.editor.gesture(Vec2::new(256.0, 256.0), pan, 1.0, 0.0);
        });
        let m = s.view_map();
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let out = target(&gpu, size);
        // how many pixels of the squares' middle row show ink, within each
        let across = |px: &[u8], x: f32| {
            let y = (m[3] * 125.0 + m[5]) as u32;
            let (from, to) = ((m[0] * x + m[4]) as u32, (m[0] * (x + 50.0) + m[4]) as u32);
            // (red against the grey round the page, dark or light)
            let red = |x: u32| {
                let at = ((y * size.0 + x) * 4) as usize;
                px[at].saturating_sub(px[at + 1]) > 100
            };
            (from..to).filter(|x| red(*x)).count()
        };
        frame(&s, &gpu, &mut r, &out, size);
        let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
        let first = [across(&px, 900.0), across(&px, 490.0)];
        until_settled(&s, &gpu, &mut r, &out, size);
        let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
        let settled = [across(&px, 900.0), across(&px, 490.0)];
        println!("at {zoom}: {first:?} pixels across the squares at first, {settled:?} settled");
        let wants = (50.0 * zoom) as usize - 2;
        if first.iter().chain(&settled).any(|n| *n < wants) {
            cut.push(format!("at {zoom}: {first:?} at first, {settled:?} settled, of {wants}"));
        }
    }
    assert!(cut.is_empty(), "the squares cut or gone: {cut:?}");
}

/// A tester's vector strokes flickered past 100 %: while one was drawn, frame after frame showed
/// the layer without it. A layer's picture runs ahead of its shapes while a stroke is under way
/// (the stroke becomes a shape when the pen lifts), and the sharp picture drawn from its shapes was
/// made for its picture as it stood: each frame that came before the next sample matched it and
/// showed the layer as it was before the stroke. Every frame while a line is drawn and held still
/// shows the line, and once lifted it shows sharp.
#[test]
fn a_vector_stroke_under_way_past_100_percent_shows_on_every_frame() {
    use tooncraft_engine::brush::BrushMode;
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let p = vector_project((256, 256), &[([20.0, 20.0, 60.0, 60.0], 0x000000)]);
    let s = session_at(p, size, 2.0);
    // a line brush, in black
    assert!(s.open_brush_editor());
    s.with(|st| st.editor.edit_brush(|b| b.working.mode = BrushMode::VectorStroke));
    s.close_brush_editor(true);
    s.with(|st| st.editor.set_colour(Rgba::BLACK));
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    until_settled(&s, &gpu, &mut r, &out, size);
    let m = s.view_map();
    assert!((m[0] - 2.0).abs() < 1e-3 && m[1] == 0.0, "the view at 200 %: {m:?}");
    let screen = |x: f32, y: f32| Vec2::new(m[0] * x + m[4], m[3] * y + m[5]);
    let red = |px: &[u8], x: f32, y: f32| {
        let p = screen(x, y);
        px[((p.y as u32 * size.0 + p.x as u32) * 4) as usize]
    };
    // a line laid from (150, 100) to (200, 100) and held there: frames come with no new samples
    s.with(|st| {
        assert!(st.editor.stroke_begin(screen(150.0, 100.0), 1.0));
        for i in 1..=50 {
            st.editor.stroke_to(screen(150.0 + i as f32, 100.0), 1.0);
        }
    });
    let (mut frames, mut without) = (0, 0);
    while frames < 60 && (frames < 10 || s.wants_frames()) {
        std::thread::sleep(Duration::from_millis(8));
        frame(&s, &gpu, &mut r, &out, size);
        let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
        frames += 1;
        if red(&px, 175.0, 100.0) > 128 {
            without += 1;
        }
    }
    s.with(|st| st.editor.stroke_end());
    until_settled(&s, &gpu, &mut r, &out, size);
    let after = read_texture(&gpu, &out, size.0, size.1).unwrap();
    eprintln!("a line held under way at 200 %: {without} of {frames} frames without it");
    assert_eq!(without, 0, "frames showing the layer without the line under way");
    assert!(red(&after, 175.0, 100.0) < 128 && red(&after, 40.0, 40.0) < 128, "the line and the square, lifted");
}

/// A tester drew round a page of one pixel, zoomed in on it: while the pen was down the canvas
/// showed only the page and a pixel past each edge of it, everything drawn farther off gone until
/// the pen lifted (the composite reached a page's size past the page and no more, and while a
/// stroke is under way past 100 % its layer's sharp picture, which held all of it, is left out).
/// Every frame while a line is drawn shows the line and the shape farther off, the page in sight.
#[test]
fn a_vector_stroke_round_a_tiny_page_shows_past_it_while_it_is_drawn() {
    use tooncraft_engine::brush::BrushMode;
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    // the page, and a shape three pixels off it
    let p = vector_project((1, 1), &[([-4.0, -4.0, -2.0, -2.0], 0xFF0000)]);
    let s = session_at(p, size, 50.0);
    assert!(s.open_brush_editor());
    s.with(|st| st.editor.edit_brush(|b| b.working.mode = BrushMode::VectorStroke));
    s.close_brush_editor(true);
    s.with(|st| {
        st.editor.set_colour(Rgba::from_rgb_hex(0xFF0000));
        st.editor.set_brush_size_px(1.0);
    });
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    until_settled(&s, &gpu, &mut r, &out, size);
    let m = s.view_map();
    assert!((m[0] - 50.0).abs() < 1e-2 && m[1] == 0.0, "the view at 5000 %: {m:?}");
    let screen = |x: f32, y: f32| Vec2::new(m[0] * x + m[4], m[3] * y + m[5]);
    // (red against the grey round the page)
    let inked = |px: &[u8], x: f32, y: f32| {
        let p = screen(x, y);
        let at = ((p.y as u32 * size.0 + p.x as u32) * 4) as usize;
        px[at].saturating_sub(px[at + 1]) > 100
    };
    let shape = (-3.0, -3.0);
    // a line two pixels under the page, from well left of it to well right, a frame a sample
    s.with(|st| assert!(st.editor.stroke_begin(screen(-3.5, 3.5), 1.0)));
    let (mut frames, mut without) = (0, Vec::new());
    for i in 1..=32 {
        let x = -3.5 + i as f32 * 0.25;
        s.with(|st| st.editor.stroke_to(screen(x, 3.5), 1.0));
        frame(&s, &gpu, &mut r, &out, size);
        let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
        frames += 1;
        // (what was laid two pixels behind the pen, past where smoothing holds it back)
        let line = i < 12 || inked(&px, x - 2.0, 3.5);
        if !line || !inked(&px, shape.0, shape.1) {
            without.push(i);
        }
    }
    s.with(|st| st.editor.stroke_end());
    until_settled(&s, &gpu, &mut r, &out, size);
    let after = read_texture(&gpu, &out, size.0, size.1).unwrap();
    println!("a line drawn under a page of one pixel: {} of {frames} frames cut: {without:?}", without.len());
    assert!(inked(&after, 0.5, 3.5) && inked(&after, shape.0, shape.1), "the line and the shape, lifted");
    assert!(without.is_empty(), "frames without the line or the shape: {without:?} of {frames}");
}

/// A tester's vector strokes flickered: as one lifted, the shapes it merged into vanished for a few
/// frames. Strokes of each vector brush laid over a shape at 70 % and 200 %, a frame drawn every
/// few samples and for a while after the lift: the shape and, once lifted, the stroke show in every
/// frame.
#[test]
fn vector_strokes_never_hide_the_shapes_they_are_laid_on_as_they_lift() {
    use tooncraft_engine::brush::BrushMode;
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let mut trouble = Vec::new();
    for mode in [BrushMode::VectorShape, BrushMode::VectorStroke] {
        for zoom in [0.7, 2.0] {
            let p = vector_project((256, 256), &[([20.0, 20.0, 60.0, 60.0], 0x000000)]);
            let s = session_at(p, size, zoom);
            assert!(s.open_brush_editor());
            s.with(|st| st.editor.edit_brush(|b| b.working.mode = mode));
            s.close_brush_editor(true);
            s.with(|st| st.editor.set_colour(Rgba::BLACK));
            let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
            let out = target(&gpu, size);
            until_settled(&s, &gpu, &mut r, &out, size);
            let m = s.view_map();
            let screen = |x: f32, y: f32| Vec2::new(m[0] * x + m[4], m[3] * y + m[5]);
            let red = |px: &[u8], x: f32, y: f32| {
                let p = screen(x, y);
                px[((p.y as u32 * size.0 + p.x as u32) * 4) as usize]
            };
            let (mut frames, mut hidden, mut unlaid) = (0, 0, 0);
            let mut look = |r: &mut Renderer, lifted: bool| {
                frame(&s, &gpu, r, &out, size);
                let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
                frames += 1;
                hidden += usize::from(red(&px, 28.0, 52.0) > 128);
                unlaid += usize::from(lifted && red(&px, 100.0, 40.0) > 128);
            };
            // strokes from inside the shape out to the right, two in a row
            for k in 0..2 {
                let y = 40.0 + 6.0 * k as f32;
                s.with(|st| assert!(st.editor.stroke_begin(screen(40.0, y), 1.0)));
                for i in 1..=40 {
                    s.with(|st| st.editor.stroke_to(screen(40.0 + 2.0 * i as f32, y), 1.0));
                    if i % 4 == 0 {
                        look(&mut r, false);
                    }
                }
                s.with(|st| st.editor.stroke_end());
                for _ in 0..12 {
                    std::thread::sleep(Duration::from_millis(8));
                    look(&mut r, true);
                }
            }
            eprintln!(
                "{mode:?} at {zoom}: of {frames} frames, {hidden} without the shape, {unlaid} lifted without the stroke"
            );
            if hidden + unlaid > 0 {
                trouble.push(format!(
                    "{mode:?} at {zoom}: {hidden} frames without the shape, {unlaid} without the stroke"
                ));
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}

/// As [`vector_strokes_never_hide_the_shapes_they_are_laid_on_as_they_lift`] with the system short
/// of memory around each lift (a tablet's log said so every few seconds): the GPU's textures kept
/// only to draw quicker and the session's caches let go of during the stroke, just before it lifts
/// and just after.
#[test]
fn vector_strokes_never_hide_the_shapes_they_are_laid_on_when_memory_runs_short() {
    use tooncraft_engine::brush::BrushMode;
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let mut trouble = Vec::new();
    for mode in [BrushMode::VectorShape, BrushMode::VectorStroke] {
        for zoom in [0.7, 1.0, 2.0] {
            let p = vector_project((256, 256), &[([20.0, 20.0, 60.0, 60.0], 0x000000)]);
            let s = session_at(p, size, zoom);
            assert!(s.open_brush_editor());
            s.with(|st| st.editor.edit_brush(|b| b.working.mode = mode));
            s.close_brush_editor(true);
            s.with(|st| st.editor.set_colour(Rgba::BLACK));
            let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
            let out = target(&gpu, size);
            until_settled(&s, &gpu, &mut r, &out, size);
            let m = s.view_map();
            let screen = |x: f32, y: f32| Vec2::new(m[0] * x + m[4], m[3] * y + m[5]);
            let red = |px: &[u8], x: f32, y: f32| {
                let p = screen(x, y);
                px[((p.y as u32 * size.0 + p.x as u32) * 4) as usize]
            };
            let (mut frames, mut hidden, mut unlaid) = (0, 0, 0);
            let mut look = |r: &mut Renderer, lifted: bool| {
                frame(&s, &gpu, r, &out, size);
                let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
                frames += 1;
                hidden += usize::from(red(&px, 28.0, 52.0) > 128);
                unlaid += usize::from(lifted && red(&px, 100.0, 40.0) > 128);
            };
            let short = |r: &mut Renderer| {
                let _ = s.trim_memory(15);
                let _ = r.trim();
            };
            for k in 0..2 {
                let y = 40.0 + 6.0 * k as f32;
                s.with(|st| assert!(st.editor.stroke_begin(screen(40.0, y), 1.0)));
                for i in 1..=40 {
                    s.with(|st| st.editor.stroke_to(screen(40.0 + 2.0 * i as f32, y), 1.0));
                    if i == 20 || i == 40 {
                        short(&mut r);
                    }
                    if i % 4 == 0 {
                        look(&mut r, false);
                    }
                }
                s.with(|st| st.editor.stroke_end());
                short(&mut r);
                for _ in 0..12 {
                    std::thread::sleep(Duration::from_millis(8));
                    look(&mut r, true);
                }
            }
            eprintln!(
                "{mode:?} at {zoom}, short of memory: of {frames} frames, {hidden} without the shape, {unlaid} lifted without the stroke"
            );
            if hidden + unlaid > 0 {
                trouble.push(format!(
                    "{mode:?} at {zoom}: {hidden} frames without the shape, {unlaid} without the stroke"
                ));
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}

/// How many neighbouring pixels of rows `ys` within `xs` are alike and part way between the paper
/// and the ink: an edge shown as the canvas's pixels scaled up (blocky) shows such pairs.
fn alike_pairs(px: &[u8], width: u32, ys: &[u32], xs: std::ops::Range<u32>) -> usize {
    ys.iter()
        .map(|y| {
            let at = |x: u32| px[((y * width + x) * 4) as usize];
            xs.clone().filter(|&x| (8..=247).contains(&at(x)) && at(x) == at(x + 1)).count()
        })
        .sum()
}

/// A tester saw vector layers turn blocky for a moment on a quick zoom out. Halved at once from
/// 400 % to 200 %, the first frame (before the pictures for 200 % can be drawn) shows the vector
/// layer blended at the view's scale, not as the canvas's pixels; then sharp.
#[test]
fn a_quick_zoom_out_shows_vector_layers_blended_until_their_pictures_come() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let p = vector_project((256, 256), &[([60.5, 60.0, 180.5, 200.0], 0x000000)]);
    let s = session_at(p, size, 4.0);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    until_settled(&s, &gpu, &mut r, &out, size);
    let mid = Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    s.with(|st| st.editor.gesture(mid, Vec2::ZERO, 0.5, 0.0));
    frame(&s, &gpu, &mut r, &out, size);
    let first = read_texture(&gpu, &out, size.0, size.1).unwrap();
    let times = until_settled(&s, &gpu, &mut r, &out, size);
    let settled = read_texture(&gpu, &out, size.0, size.1).unwrap();
    let m = s.view_map();
    assert!((m[0] - 2.0).abs() < 1e-3 && m[1] == 0.0, "the view at 200 %: {m:?}");
    // the left edge, canvas x 60.5, on rows of canvas y 80 to 180
    let x = (m[0] * 60.5 + m[4]) as u32;
    let rows: Vec<u32> = (80..=180).step_by(10).map(|y| (m[3] * y as f32 + m[5]) as u32).collect();
    let xs = x - 10..x + 10;
    let (f, a) = (alike_pairs(&first, size.0, &rows, xs.clone()), alike_pairs(&settled, size.0, &rows, xs.clone()));
    let ramps = |px: &[u8]| rows.iter().map(|&y| ramp(px, size.0, y, xs.clone())).max().unwrap_or(0);
    eprintln!(
        "halved to 200 %: the first frame {f} pairs of edge pixels alike over {} rows (ramp {} px at most); settled          over {} frames, {a} pairs (ramp {} px)",
        rows.len(),
        ramps(&first),
        times.len(),
        ramps(&settled)
    );
    assert!(f == 0, "the first frame shows the canvas's pixels: {f} pairs alike");
    assert!(a == 0 && ramps(&settled) <= 2, "settled sharp");
    let ink = |px: &[u8], y: u32| xs.clone().find(|x| px[((y * size.0 + x) * 4) as usize] < 128).unwrap();
    for &y in &rows {
        assert!(ink(&first, y).abs_diff(ink(&settled, y)) <= 1, "row {y}: the edge where it was");
    }
}

/// A tester's SVG stayed pixelated: its shapes come in as path layers in a group, and only vector
/// layers were drawn again at the scale they show at, so a small file scaled up showed its layers'
/// pictures magnified, blocky. A 32-pixel square file imported as the app does, its group scaled
/// four times with the Transform card, at 100 %: its left edge shows a ramp of three pixels or more
/// at first (the layer's picture magnified), and settles to a pixel or two.
#[test]
fn an_svgs_path_layers_scaled_up_settle_sharp_at_100_percent_through_the_apps_frames() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let mut p = Project::new("svg", 256, 256, 24);
    let mut row = p.new_animation_layer("Row");
    row.drawings = vec![p.new_drawing(1, 1)];
    p.scenes[0].layers = vec![row];
    let s = session_at(p, size, 1.0);
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect x="4.3" y="4" width="20" height="24" fill="#000"/></svg>"##;
    s.with(|st| assert!(st.editor.import_svg("Square.svg", svg).is_ok()));
    // the group (selected as it comes in) scaled four times about its pivot
    s.tap_tool(crate::Tool::Pointer);
    assert!(s.set_transform_field(crate::TransformField::ScaleX, 4.0));
    assert!(s.set_transform_field(crate::TransformField::ScaleY, 4.0));
    let m = s.view_map();
    assert!((m[0] - 1.0).abs() < 1e-3 && m[1] == 0.0, "the view at 100 %: {m:?}");
    // the square's left edge, x 4.3 in the file: the group's pivot on the middle of what it holds
    // (x 3 to 26, the shape's bounds a pixel out) laid on the canvas's middle, so canvas x
    // 128 + (4.3 - 14.5) · 4 = 87.2
    let x = (87.2 + m[4]).round() as u32;
    let rows: Vec<u32> = [100.0, 128.0, 156.0].iter().map(|y| (y + m[5]) as u32).collect();
    let xs = x - 12..x + 12;
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    frame(&s, &gpu, &mut r, &out, size);
    let before = read_texture(&gpu, &out, size.0, size.1).unwrap();
    let times = until_settled(&s, &gpu, &mut r, &out, size);
    let after = read_texture(&gpu, &out, size.0, size.1).unwrap();
    for &y in &rows {
        let (b, a) = (ramp(&before, size.0, y, xs.clone()), ramp(&after, size.0, y, xs.clone()));
        let first = |px: &[u8]| xs.clone().find(|x| px[((y * size.0 + x) * 4) as usize] < 128);
        eprintln!(
            "row {y}: ramp {b} px at first, {a} px settled ({} frames); ink from x {:?} then {:?} (expected about {x})",
            times.len(),
            first(&before),
            first(&after)
        );
        assert!(b >= 3, "the first frame shows the layer's picture magnified ({b})");
        assert!(a <= 2, "settled: {a} px of ramp");
        let (fb, fa) = (first(&before).unwrap(), first(&after).unwrap());
        assert!(fb.abs_diff(fa) <= 2 && fa.abs_diff(x) <= 2, "the edge where it was: {fb} then {fa}");
    }
}
