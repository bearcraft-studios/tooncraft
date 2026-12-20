//! What the frames of a lip-synced character and of a busy animation cost (the scenes in
//! [`scenes`], shaped as two testers'): picking a marker, scrubbing to a frame and playing one, on
//! the interface's thread and on the drawing thread, and what each sends to the GPU.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use tooncraft_engine::effects::{self, EffectKind};
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::{self, EditState};
use tooncraft_gpu::{Gpu, RenderWork, Renderer, wgpu};

use crate::editor::Tool;
use crate::playback_frames_tests::phone_ms;
use crate::{Session, gather_away, paint};

pub(crate) mod scenes;

use scenes::{Drawn, On, Size, animation, talking};

const MB: u64 = 1 << 20;
/// A tester's tablet (four gigabytes, a 2000 × 1200 screen at 1.5 pixels a unit): all its memory,
/// what is free with the app open, the app's share; its screen.
const TABLET: (u64, u64, u64) = (3700 * MB, 1100 * MB, 512 * MB);
const TABLET_SCREEN: (u32, u32) = (2000, 1200);

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// A window to draw `s`'s frames into on `gpu`.
struct Window {
    target: wgpu::Texture,
    renderer: Renderer,
    size: (u32, u32),
}

impl Window {
    fn new(gpu: &Gpu, size: (u32, u32)) -> Window {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screen"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Window { target, renderer: Renderer::new(&gpu.device, format), size }
    }
}

/// What a frame cost.
#[derive(Clone, Debug, Default)]
struct Cost {
    /// The playhead stepped to it (the interface's thread; the sound kept in step).
    tick: f64,
    /// The interface's reads (its thread): the timeline and the rest, and the transform tool's box.
    reads: f64,
    gizmo: f64,
    /// The drawing thread: the session held, the pictures made away from it, sent and drawn.
    held: f64,
    made: f64,
    drawn: f64,
    /// The GPU's own time on this PC (waited for).
    gpu: f64,
    work: RenderWork,
    /// What its effects took, by kind.
    effects: Vec<(&'static str, f64)>,
}

impl Cost {
    /// The frame's whole time on the two threads, one after the other.
    fn all(&self) -> f64 {
        self.tick + self.reads + self.gizmo + self.held + self.made + self.drawn
    }
}

/// What the interface reads again on each frame shown (the editor screen's questions).
fn interface_reads(s: &Session) {
    std::hint::black_box(s.timeline());
    std::hint::black_box(s.tool_state());
    std::hint::black_box(s.wants_frames());
    std::hint::black_box(s.bone_bar());
    std::hint::black_box(s.mesh_bar());
    std::hint::black_box(s.symbol_path());
    std::hint::black_box(s.drawing_layers());
    std::hint::black_box(s.liquify_button());
    std::hint::black_box(s.edit_shape_button());
    std::hint::black_box(s.has_selection());
    std::hint::black_box(s.symbol_card());
    std::hint::black_box(s.property_tabs());
}

/// The frame `s` shows read by the interface and drawn into `w`, as the app does both.
fn shown(s: &Session, gpu: &Gpu, w: &mut Window) -> Cost {
    let mut c = Cost::default();
    let t = Instant::now();
    interface_reads(s);
    c.reads = ms(t.elapsed());
    let t = Instant::now();
    std::hint::black_box(s.transform_gizmo());
    c.gizmo = ms(t.elapsed());
    for _ in 0..4 {
        let Some((g, current)) = gather_away(&s.shared, 0.0, |_| true) else { break };
        c.held += ms(g.took);
        c.made += ms(g.worked);
        c.effects.extend(g.effects.iter().map(|e| (e.kind, ms(e.took))));
        let t = Instant::now();
        let view = w.target.create_view(&wgpu::TextureViewDescriptor::default());
        let commands = paint(&g, &mut w.renderer, &gpu.device, &gpu.queue, &view, w.size);
        gpu.queue.submit([commands]);
        c.drawn += ms(t.elapsed());
        let t = Instant::now();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        c.gpu += ms(t.elapsed());
        let r = w.renderer.work();
        c.work.sent += r.sent;
        c.work.writes += r.writes;
        c.work.laid += r.laid;
        c.work.passes += r.passes;
        c.work.moved += r.moved;
        if current {
            break;
        }
    }
    c
}

/// Waits (20 s at most) until the current frame's pictures are unpacked.
fn pictures_ready(s: &Session) {
    let started = Instant::now();
    while !s.frame_pictures_ready() && started.elapsed().as_secs() < 20 {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The costs' middle and most of each part, on a line.
fn said(what: &str, costs: &[Cost]) {
    let part = |f: &dyn Fn(&Cost) -> f64| {
        let mut v: Vec<f64> = costs.iter().map(f).collect();
        v.sort_by(f64::total_cmp);
        let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
        format!("{mean:6.2}/{:6.2}", v.last().copied().unwrap_or(0.0))
    };
    println!(
        "{what:<34} | tick {} | reads {} | box {} | held {} | made {} | drawn {} | gpu {} | all {} | sent {} MB in {} writes | passes {} | phone {}",
        part(&|c| c.tick),
        part(&|c| c.reads),
        part(&|c| c.gizmo),
        part(&|c| c.held),
        part(&|c| c.made),
        part(&|c| c.drawn),
        part(&|c| c.gpu),
        part(&|c| c.all()),
        part(&|c| c.work.sent as f64 / MB as f64),
        part(&|c| c.work.writes as f64),
        part(&|c| c.work.passes as f64),
        part(&|c| phone_ms(&c.work)),
    );
    let mut by: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
    for (kind, took) in costs.iter().flat_map(|c| &c.effects) {
        let e = by.entry(kind).or_default();
        e.0 += 1;
        e.1 += took;
    }
    for (kind, (n, took)) in by {
        println!("{:<34} |   {kind}: {n} made, {:.2} ms each", "", took / n as f64);
    }
}

/// A session on `p` on the tester's tablet, its talking layer (row `row`) selected and the
/// transform tool in hand, as it is while its markers are picked.
fn tablet(p: Project, row: usize) -> std::sync::Arc<Session> {
    let s = Session::new();
    s.set_memory(TABLET.0, TABLET.1, TABLET.2);
    s.with(|st| {
        st.editor.open(p, &EditState::default());
        st.editor.select_layer(row);
        st.editor.select_drawing_layer(0);
        st.editor.tap_tool(Tool::Pointer);
        st.editor.looping.enabled = true;
    });
    s.set_viewport(TABLET_SCREEN.0 as f32, TABLET_SCREEN.1 as f32, 1.5, 60.0, 60.0, 60.0, 200.0);
    s
}

/// The frames of the talking character stepped through as a finger scrubs them, round twice, on the
/// tester's tablet: bare, and with each effect people put on such a rig in each place.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_talking_characters_frames_timed() {
    let Ok(gpu) = Gpu::headless() else { return };
    if std::env::var("RIG_GPU_BLUR").is_ok_and(|v| v != "0") {
        crate::effects_gpu::blur_effects_on(&gpu);
    }
    const FRAMES: u32 = 48;
    let kinds = [
        ("shadow", EffectKind::new(effects::DROP_SHADOW)),
        ("stroke", EffectKind::new(effects::STROKE)),
        ("blur", EffectKind::new(effects::GAUSSIAN_BLUR)),
        ("adjust", EffectKind::Adjustments { hue: 0.1, saturation: 0.1, brightness: 0.1, contrast: 0.1 }),
        ("sharpness", EffectKind::new(effects::SHARPNESS)),
        ("chroma", EffectKind::new(effects::CHROMA_KEY)),
    ];
    let mut cases = vec![("flat, no effect".to_owned(), false, None), ("a symbol, no effect".to_owned(), true, None)];
    for (name, kind) in &kinds {
        for on in [On::Mouth, On::Face, On::Character] {
            cases.push((format!("{name} on {on:?}"), on == On::Character, Some((on, kind.clone()))));
        }
    }
    let only = std::env::var("RIG_CASES").unwrap_or_default();
    for (name, as_symbol, fx) in cases {
        if !only.is_empty() && !only.split(',').any(|o| name.contains(o)) {
            continue;
        }
        let s = tablet(talking(FRAMES, as_symbol, fx), usize::from(!as_symbol));
        let mut w = Window::new(&gpu, TABLET_SCREEN);
        w.renderer.set_budgets(s.with(|st| st.memory.gpu_budgets()));
        s.go_to_frame(1);
        pictures_ready(&s);
        let first = shown(&s, &gpu, &mut w);
        said(&format!("{name}: first"), &[first]);
        for round in 1..=2 {
            let costs: Vec<Cost> = (1..=FRAMES)
                .map(|f| {
                    s.go_to_frame(f);
                    shown(&s, &gpu, &mut w)
                })
                .collect();
            said(&format!("{name}: round {round}"), &costs);
        }
    }
}

/// Select From Markers opened on the mouth (each cell's picture made) and markers picked in it, a
/// new one on each frame gone to.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_marker_pickers_pictures_and_picks_timed() {
    let Ok(gpu) = Gpu::headless() else { return };
    for (name, as_symbol) in [("the mouth", false), ("the whole character", true)] {
        let s = tablet(talking(48, as_symbol, None), usize::from(!as_symbol));
        if as_symbol {
            // (markers on the character's own clip)
            s.with(|st| {
                let p = &mut st.editor.project;
                let list = p.symbols.first().map(|m| m.clip.markers.clone()).unwrap_or_default();
                if let Some(c) = p.symbols.get_mut(1) {
                    c.clip.markers = list;
                }
            });
        }
        let mut w = Window::new(&gpu, TABLET_SCREEN);
        w.renderer.set_budgets(s.with(|st| st.memory.gpu_budgets()));
        pictures_ready(&s);
        let _ = shown(&s, &gpu, &mut w);
        let list = s.marker_picker();
        println!("{name}: {} markers", list.len());
        let t = Instant::now();
        let each: Vec<f64> = list
            .iter()
            .map(|m| {
                let t = Instant::now();
                s.with(|st| std::hint::black_box(st.editor.marker_thumbnail(m.index, 210, 210)));
                ms(t.elapsed())
            })
            .collect();
        println!(
            "  the picker's pictures at 210 px: {:.1} ms in all; each {}",
            ms(t.elapsed()),
            each.iter().map(|t| format!("{t:.1}")).collect::<Vec<_>>().join(" ")
        );
        let t = Instant::now();
        for _ in 0..20 {
            std::hint::black_box(s.marker_picker_version());
        }
        println!("  the pictures' version: {:.3} ms", ms(t.elapsed()) / 20.0);
        let mut picks = Vec::new();
        let mut costs = Vec::new();
        for n in 0..14u32 {
            s.go_to_frame(2 + 3 * n);
            let _ = shown(&s, &gpu, &mut w);
            let t = Instant::now();
            s.pick_marker((n * 3 + 1) % list.len().max(1) as u32);
            picks.push(ms(t.elapsed()));
            costs.push(shown(&s, &gpu, &mut w));
        }
        println!("  a pick: {}", picks.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>().join(" "));
        said("  the frame after a pick", &costs);
    }
}

/// How a paced play went: each frame drawn when its time came.
#[derive(Debug, Default)]
struct Played {
    costs: Vec<Cost>,
    /// Frames drawn with pictures of theirs still packed (the canvas keeps the layer's last
    /// picture meanwhile).
    short: usize,
    /// Frames whose work took longer than their time, and frames left out for it.
    over: usize,
    left_out: usize,
}

/// `rounds` of `s`'s frames played on `gpu` against the clock at 24 frames a second: the playhead
/// ticked to now, the frame read and drawn.
fn played(s: &Session, gpu: &Gpu, w: &mut Window, frames: u32, rounds: u32) -> Vec<Played> {
    s.go_to_frame(1);
    pictures_ready(s);
    let _ = shown(s, gpu, w);
    let mut out = Vec::new();
    let started = Instant::now();
    let t = Instant::now();
    s.with(|st| st.editor.play_pause(0.0));
    println!("  play pressed: {:.2} ms", ms(t.elapsed()));
    let step = 1.0 / 24.0;
    let mut n = 0u32;
    for _ in 0..rounds {
        let mut p = Played::default();
        let end = n + frames;
        while n < end {
            let due = f64::from(n) * step;
            let now = started.elapsed().as_secs_f64();
            if now < due {
                std::thread::sleep(Duration::from_secs_f64(due - now));
            }
            let t = Instant::now();
            s.with(|st| st.editor.tick(started.elapsed().as_secs_f64()));
            let ticked = ms(t.elapsed());
            p.short += usize::from(!s.with(|st| st.editor.pictures_now()).is_empty());
            let c = Cost { tick: ticked, ..shown(s, gpu, w) };
            let took = t.elapsed().as_secs_f64();
            p.costs.push(c);
            p.over += usize::from(took > step);
            let next = ((started.elapsed().as_secs_f64() / step).floor() as u32 + 1).max(n + 1);
            p.left_out += (next - n - 1) as usize;
            n = next;
        }
        out.push(p);
    }
    s.with(|st| st.editor.play_pause(started.elapsed().as_secs_f64()));
    out
}

/// A busy animation opened from its file and played on a computer against the clock, round twice:
/// drawn in pixels and in vector lines, bare and with effects, with the memory its pictures may
/// take as the app gives it and as a project of a gigabyte leaves it.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn a_busy_animation_played_timed() {
    let Ok(gpu) = Gpu::headless() else { return };
    crate::effects_gpu::blur_effects_on(&gpu);
    const FRAMES: u32 = 96;
    const SCREEN: (u32, u32) = (1920, 1080);
    let size = |drawn, effects| Size { frames: FRAMES, rows: 10, drawn, characters: 2, effects, sounds: 3 };
    let only = std::env::var("RIG_CASES").unwrap_or_default();
    for (name, size, short) in [
        ("pixels", size(Drawn::Pixels, false), false),
        ("pixels, short of room", size(Drawn::Pixels, false), true),
        ("pixels, effects", size(Drawn::Pixels, true), false),
        ("lines", size(Drawn::Lines, false), false),
        ("lines, effects", size(Drawn::Lines, true), false),
    ] {
        if !only.is_empty() && !only.split(',').any(|o| name.contains(o)) {
            continue;
        }
        let t = Instant::now();
        let bytes = projfile::write(&animation(size), &EditState::default(), 1_700_000_000).unwrap();
        println!("{name}: made in {:.1} s, {} MB", t.elapsed().as_secs_f64(), bytes.len() as u64 / MB);
        let s = Session::new();
        s.set_viewport(SCREEN.0 as f32, SCREEN.1 as f32, 1.0, 60.0, 60.0, 60.0, 250.0);
        let t = Instant::now();
        s.open_project_file(bytes).unwrap();
        pictures_ready(&s);
        println!("  opened in {:.2} s", t.elapsed().as_secs_f64());
        if short {
            tooncraft_engine::unpack::set_budget(tooncraft_engine::unpack::packed_bytes());
        }
        s.with(|st| {
            st.editor.tap_tool(Tool::Pointer);
            st.editor.looping.enabled = true;
        });
        println!(
            "  pictures packed {} MB, unpacked within {} MB",
            tooncraft_engine::unpack::packed_bytes() / MB,
            tooncraft_engine::unpack::limit() / MB
        );
        let mut w = Window::new(&gpu, SCREEN);
        let gone = tooncraft_engine::unpack::let_go_count();
        for (round, p) in played(&s, &gpu, &mut w, FRAMES, 2).iter().enumerate() {
            said(&format!("{name}: round {}", round + 1), &p.costs);
            println!(
                "{:<34} | {} frames drawn, {} over their time, {} left out, {} with pictures still packed",
                "",
                p.costs.len(),
                p.over,
                p.left_out,
                p.short
            );
        }
        println!("  let go of {} pictures while playing", tooncraft_engine::unpack::let_go_count() - gone);
        // the same frames stepped through, nothing hurried
        let costs: Vec<Cost> = (1..=FRAMES)
            .map(|f| {
                s.go_to_frame(f);
                pictures_ready(&s);
                shown(&s, &gpu, &mut w)
            })
            .collect();
        said(&format!("{name}: stepped"), &costs);
        // and one frame drawn again and again, as a screen of 60 Hz asks between the animation's
        let costs: Vec<Cost> = (0..20).map(|_| shown(&s, &gpu, &mut w)).collect();
        said(&format!("{name}: the same frame again"), &costs);
        // (the budget is the whole process's)
        tooncraft_engine::unpack::set_budget(tooncraft_engine::unpack::MOST_BUDGET);
    }
    crate::effects_gpu::blur_effects_off();
}

/// The selected layer's picture (the symbol's frame, drawn on the processor only when read).
fn selected_picture(s: &Session) -> tooncraft_engine::raster::Raster {
    s.with(|st| {
        let i = st.editor.selected_drawing_layer();
        st.editor.current_drawing().unwrap().layers[i].pixels.clone()
    })
}

/// A symbol layer selected with the transform tool in hand, as it is while its markers are picked:
/// the box round it on each frame scrubbed to comes from the pictures its frame lays, the whole
/// frame never drawn on the processor for it (it was, the session held and the interface waiting:
/// 20 to 30 ms a frame on the PC for a character of a dozen layers, many times that on a tablet),
/// and it is the box the drawn frame has.
#[test]
fn scrubbing_with_a_symbol_selected_never_draws_its_frame_for_the_tools_box() {
    for (name, as_symbol) in [("the mouth", false), ("the character", true)] {
        let s = tablet(talking(48, as_symbol, None), usize::from(!as_symbol));
        let (mut boxes, mut draws) = (Vec::new(), Vec::new());
        // (the first frame's pictures read, as each is once)
        let _ = gather_away(&s.shared, 0.0, |_| true);
        let _ = s.transform_gizmo();
        let mut last = selected_picture(&s);
        for f in 2..=30u32 {
            s.go_to_frame(f);
            let _ = gather_away(&s.shared, 0.0, |_| true);
            let t = Instant::now();
            let gizmo = s.transform_gizmo().expect("a box round the symbol");
            boxes.push(ms(t.elapsed()));
            let picture = selected_picture(&s);
            // (the frame before shows the same: its picture, drawn below to compare with)
            if picture.stamp() == last.stamp() {
                continue;
            }
            last = picture.clone();
            assert!(picture.is_undrawn(), "{name}, frame {f}: its frame was drawn on the processor for its box");
            let t = Instant::now();
            let painted = picture.painted_bounds();
            draws.push(ms(t.elapsed()));
            // the box told is the one the frame drawn has: asked again with it drawn, the same
            assert!(!picture.is_undrawn() && !painted.is_empty());
            let again = s.transform_gizmo().expect("the same box");
            assert_eq!(gizmo.corners, again.corners, "{name}, frame {f}");
        }
        assert!(draws.len() >= 8, "{name}: {} pictures over 30 frames", draws.len());
        let mid = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let (told, drawn) = (mid(&mut boxes), mid(&mut draws));
        println!("{name}: its box {told:.3} ms a frame; its frame drawn on the processor {drawn:.2} ms");
        if as_symbol {
            assert!(told * 10.0 < drawn, "{name}: its box {told:.3} ms against {drawn:.2} ms drawn");
        }
    }
}

/// A few rows of vector lines played from their file: the pictures a frame shows that aren't drawn
/// from their shapes yet are drawn away from the session, on every worker, and shown whole on the
/// frame they belong to (they were drawn one after another as the frame was gathered, the session
/// held for all of it).
#[test]
fn a_played_frames_pictures_are_drawn_with_the_session_let_go() {
    let size = Size { frames: 12, rows: 3, drawn: Drawn::Lines, characters: 0, effects: false, sounds: 0 };
    let bytes = projfile::write(&animation(size), &EditState::default(), 1_700_000_000).unwrap();
    let opened = projfile::read(&bytes).unwrap();
    let s = Session::new();
    s.with(|st| st.editor.open(opened.project, &opened.state));
    s.set_viewport(1280.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.with(|st| st.editor.play_pause(0.0));
    let (mut held, mut worked) = (0.0, 0.0);
    for f in 0..6u32 {
        s.with(|st| st.editor.tick((f64::from(f) + 0.5) / 24.0));
        let (g, current) = gather_away(&s.shared, 0.0, |_| true).expect("gathered");
        assert!(current && s.with(|st| st.editor.pictures_shown()).is_empty(), "frame {}: not whole", f + 1);
        held += ms(g.took);
        worked += ms(g.worked);
    }
    println!("six frames of three rows of lines: the session held {held:.1} ms, their pictures {worked:.1} ms");
    assert!(held * 3.0 < worked, "held {held:.1} ms of {worked:.1} ms");
}

/// A character's symbol under a shadow, played: where the shadow's picture is at hand, the symbol's own
/// frame isn't drawn on the processor (it was, the session held, for a picture nothing showed: 12 ms
/// a frame on the PC).
#[test]
fn a_symbol_under_effects_already_made_is_not_drawn_again_as_it_plays() {
    let size = Size { frames: 6, rows: 1, drawn: Drawn::Pixels, characters: 1, effects: true, sounds: 0 };
    let s = tablet(animation(size), 1);
    s.with(|st| st.editor.play_pause(0.0));
    assert!(gather_away(&s.shared, 0.0, |_| true).is_some());
    assert!(!selected_picture(&s).is_undrawn(), "drawn for its shadow");
    // memory lets go of it
    assert!(selected_picture(&s).packed_part().is_some_and(|p| p.let_go()) && selected_picture(&s).is_undrawn());
    // the next frame, the same mouth showing
    s.with(|st| st.editor.tick(1.5 / 24.0));
    let (g, _) = gather_away(&s.shared, 0.0, |_| true).expect("gathered");
    println!("the frame after: the session held {:.2} ms, its pictures {:.2} ms", ms(g.took), ms(g.worked));
    assert!(selected_picture(&s).is_undrawn(), "drawn though its shadow's picture shows");
}

/// Select From Markers opened on a mouth: its markers' pictures take a part of what a picture of as
/// many layers filling the canvas takes (they took the same: 0.6 s for fourteen mouths and 2.8 s for
/// fourteen of the whole character on the PC, many times that on a tablet, its processor taken from
/// all else meanwhile).
#[test]
fn a_markers_picture_takes_what_its_drawing_covers() {
    let s = tablet(talking(48, false, None), 1);
    let picture = |s: &Session| {
        (0..5u32)
            .map(|k| {
                let t = Instant::now();
                s.with(|st| std::hint::black_box(st.editor.marker_thumbnail(k, 210, 210).expect("a mouth")));
                ms(t.elapsed())
            })
            .fold(f64::INFINITY, f64::min)
    };
    let mouth = picture(&s);
    s.with(|st| {
        let (w, h) = scenes::CANVAS;
        let full = scenes::ellipse([w as f32 / 2.0, h as f32 / 2.0], [2000.0, 1200.0], [90, 60, 30], None, false);
        for d in &mut st.editor.project.symbols[0].clip.layers[0].drawings {
            d.layers.iter_mut().for_each(|l| l.pixels = full.clone());
        }
    });
    let whole = picture(&s);
    println!("a marker's picture: {mouth:.2} ms for a mouth, {whole:.2} ms for a canvas filled");
    assert!(mouth * 4.0 < whole, "{mouth:.2} ms against {whole:.2} ms");
}
