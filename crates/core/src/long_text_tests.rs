//! Long texts through the app: pasted, typed on, their box made wider and narrower, scaled, zoomed,
//! played, exported and saved, always shown whole (a tester's nine lines ended at one straight line
//! down the box, a page's width from its left, white after it). Each is held against the same text
//! drawn at once on a sheet larger than it, shown as a painted layer.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use tooncraft_engine::easing::Easing;
use tooncraft_engine::export::frames::At;
use tooncraft_engine::export::render::{Antialiasing, Resampling};
use tooncraft_engine::geom::{Affine, IRect, Vec2};
use tooncraft_engine::keyframes::{FLOAT, KeyValue};
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::projfile::{self, EditState};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::text::END_TRIM;
use tooncraft_gpu::{Gpu, Renderer, read_texture, wgpu};

use crate::Session;
use crate::editor::{Editor, TextMenuItem, Tool};
use crate::sharp_tests::{session_at, target, until_settled};

const CANVAS: (u32, u32) = (480, 270);
const WINDOW: (u32, u32) = (1200, 700);
const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor \
    incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation \
    ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit";
/// Room left round the text on the sheet it is drawn on whole (ink may stick out of its box).
const ROOM: i32 = 64;

fn blank() -> Project {
    Project::new("long text", CANVAS.0, CANVAS.1, 24)
}

fn text_layer(p: &Project) -> &DrawingLayer {
    let layers = p.scenes[0].layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers);
    layers.into_iter().find(|l| l.text.is_some()).expect("a text layer")
}

fn text_layer_mut(p: &mut Project) -> &mut DrawingLayer {
    let layers = p.scenes[0].layers.iter_mut().flat_map(|r| &mut r.drawings).flat_map(|d| &mut d.layers);
    layers.into_iter().find(|l| l.text.is_some()).expect("a text layer")
}

/// What text layer `l` shows, drawn at once on a sheet of its own that holds all of it: the pixels
/// and the box they lie in (the layer's own space).
fn drawn_whole(l: &DrawingLayer) -> (Vec<u8>, IRect) {
    let t = l.text.as_ref().unwrap();
    let b = t.bounds();
    let area = IRect::new(b.x0 - ROOM, b.y0 - ROOM, b.x1 + ROOM, b.y1 + ROOM);
    let to = Affine::translate(Vec2::new(-area.x0 as f32, -area.y0 as f32));
    let sheet = t.draw_mapped(&l.keyframes, t.drawn_at, to, (area.width(), area.height()));
    (sheet.read_rect(sheet.bounds()), area)
}

/// How many pixels of `a` and `b` differ by more than rounding.
fn unlike(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 24))
        .count()
}

/// Checks that text layer `l`'s picture holds its whole text.
fn holds_all(l: &DrawingLayer, what: &str) {
    let (whole, area) = drawn_whole(l);
    assert!(whole.as_chunks::<4>().0.iter().any(|p| p[3] > 128), "{what}: something is drawn");
    assert_eq!(unlike(&l.pixels.read_rect_any(area), &whole), 0, "{what}: pixels unlike the whole text's");
}

/// `p` with its text layer's picture painted on a pixel layer from [`drawn_whole`].
fn painted(p: &Project) -> Project {
    let mut p = p.clone();
    let l = text_layer_mut(&mut p);
    let (whole, area) = drawn_whole(l);
    let mut r = Raster::new(CANVAS.0, CANVAS.1).reaching(area);
    r.paste_any(area.x0, area.y0, area.width(), area.height(), &whole);
    l.text = None;
    l.pixels = r;
    p
}

/// A tap with the text tool near the page's top left, for a new text in orange (seen on the paper
/// and off the page alike).
fn start_text(e: &mut Editor) {
    e.tap_tool(Tool::Text);
    let at = e.view().to_screen().apply(Vec2::new(12.0, 10.0));
    e.set_pen_time(1.0);
    assert!(e.stroke_begin(at, 1.0));
    e.stroke_end();
    let l = text_layer_mut(&mut e.project);
    l.text.as_mut().unwrap().colour = tooncraft_engine::colour::Rgba::from_rgb_hex(0xFF_80_00);
}

/// Scales the text to `k` of its size, its box's top left staying near the page's: a box wider than
/// the page then ends on it, and where the page's width of it ends is in the middle of the page.
fn scale(e: &mut Editor, k: f32) {
    let t = &mut text_layer_mut(&mut e.project).transform;
    t.scale = Vec2::new(k, k);
    t.position = Vec2::new(12.0, 10.0) + t.pivot.unwrap() * k;
}

/// Drags the box's right handle until the box is `width` of its own pixels wide.
fn widen(e: &mut Editor, width: f32) {
    let g = e.text_gizmo(false).expect("being edited");
    let handle = Vec2::new(g.handles[1].x, g.handles[1].y);
    let scale = e.view().zoom() * text_layer(&e.project).transform.scale.x;
    let had = text_layer(&e.project).text.as_ref().unwrap().laid.width;
    let to = handle + Vec2::new((width - had) * scale, 0.0);
    assert!(e.stroke_begin(handle, 1.0));
    e.stroke_to(handle.lerp(to, 0.5), 1.0);
    e.stroke_to(to, 1.0);
    e.stroke_end();
    let t = text_layer(&e.project).text.as_ref().unwrap();
    assert!(t.wrap && (t.width - width).abs() < 2.0, "{} for {width}", t.width);
}

#[test]
fn a_long_text_pasted_typed_on_and_its_box_dragged_is_drawn_whole() {
    let s = session_at(blank(), WINDOW, 1.0);
    s.with(|st| {
        let e = &mut st.editor;
        start_text(e);
        // one long line, many pages wide
        e.text_menu_pick(TextMenuItem::Paste, Some(LOREM.into()));
        let wide = text_layer(&e.project).text.as_ref().unwrap().laid.width;
        assert!(wide > 6.0 * CANVAS.0 as f32 && wide < 8000.0, "{wide}");
        holds_all(text_layer(&e.project), "pasted");
        widen(e, 700.0);
        holds_all(text_layer(&e.project), "narrowed to 700");
        for word in [" in", " voluptate", " velit", " esse", "\ncillum"] {
            assert!(e.text_insert(word));
            holds_all(text_layer(&e.project), word);
        }
        for width in [1500.0, 200.0, 950.0] {
            widen(e, width);
            holds_all(text_layer(&e.project), &format!("{width} wide"));
        }
        // (200 wide it runs far below the page's height too)
        assert!(e.text_delete(false));
        holds_all(text_layer(&e.project), "a character deleted");
        assert!(e.undo());
        holds_all(text_layer(&e.project), "undone");
    });
}

/// The window's pixels with `s` settled.
fn shown(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture) -> Vec<u8> {
    until_settled(s, gpu, r, out, WINDOW);
    read_texture(gpu, out, WINDOW.0, WINDOW.1).unwrap()
}

/// How many pixels are of the text's colour, mixed with the paper's white or not.
fn orange(px: &[u8]) -> usize {
    px.as_chunks::<4>().0.iter().filter(|p| p[0] > 200 && p[0].saturating_sub(p[2]) > 60).count()
}

#[test]
fn a_long_text_shows_whole_in_the_window_at_every_zoom() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let live = session_at(blank(), WINDOW, 1.0);
    let whole = session_at(blank(), WINDOW, 1.0);
    let mut renderers = [0, 1].map(|_| Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm));
    let out = target(&gpu, WINDOW);
    live.with(|st| {
        start_text(&mut st.editor);
        st.editor.text_menu_pick(TextMenuItem::Paste, Some(LOREM.into()));
    });
    // (box width, layer's scale: scaled down, the text's right part lies in the middle of the page)
    for (width, k) in [(700.0, 1.0), (1000.0, 1.0), (900.0, 0.4), (300.0, 0.4), (1100.0, 0.4)] {
        live.with(|st| {
            let e = &mut st.editor;
            widen(e, width);
            scale(e, k);
        });
        let p = live.with(|st| st.editor.project.clone());
        whole.with(|st| st.editor.project = painted(&p));
        for zoom in [0.5, 0.25, 2.0, 1.0] {
            for s in [&live, &whole] {
                s.with(|st| {
                    let by = zoom / st.editor.view().zoom();
                    st.editor.gesture(Vec2::new(600.0, 350.0), Vec2::ZERO, by, 0.0);
                });
            }
            let what = format!("{width} wide, scaled {k}, at {zoom}");
            let [a, b] = &mut renderers;
            let got = shown(&live, &gpu, a, &out);
            let want = shown(&whole, &gpu, b, &out);
            assert!(orange(&want) > 200, "{what}: the text shows ({})", orange(&want));
            assert_eq!(unlike(&got, &want), 0, "{what}: {} of {} orange pixels", orange(&got), orange(&want));
        }
    }
}

#[test]
fn a_long_text_is_whole_played_exported_rasterized_and_saved() {
    let s = session_at(blank(), WINDOW, 1.0);
    let p = s.with(|st| {
        let e = &mut st.editor;
        start_text(e);
        e.text_menu_pick(TextMenuItem::Paste, Some(LOREM.into()));
        widen(e, 1000.0);
        scale(e, 0.4);
        e.project.clone()
    });
    let exported = |p: &Project| {
        let aa = Antialiasing { passes: 1, always: false };
        crate::export::draw(p, At { scene: 0, frame: 1 }, p.width, p.height, Resampling::Standard, aa)
    };
    let (got, want) = (exported(&p), exported(&painted(&p)));
    assert!(orange(&want) > 200);
    assert_eq!(unlike(&got, &want), 0, "the export");
    // a project file read back: drawn again from its text
    let bytes = projfile::write(&p, &EditState::default(), 0).unwrap();
    let back = projfile::read(&bytes).unwrap().project;
    holds_all(text_layer(&back), "read from its file");
    assert_eq!(unlike(&exported(&back), &want), 0, "the export of the file read back");
    // keys drawing it anew on each frame, as it plays
    let mut l = text_layer(&p).clone();
    let c = l.keyframes.channel_mut(END_TRIM, FLOAT).unwrap();
    c.set(0, KeyValue::Float(0.2), &Easing::default());
    c.set(10, KeyValue::Float(1.0), &Easing::default());
    for frame in [3, 7, 10] {
        assert!(l.show_at(frame));
        holds_all(&l, &format!("frame {frame}"));
    }
    // rasterized (as it shows on the page), and on the page past where a page's width of it ends
    let past = |px: &[u8]| {
        let from = (12.0 + 0.4 * CANVAS.0 as f32) as usize;
        px.chunks(CANVAS.0 as usize * 4).map(|row| orange(&row[from * 4..])).sum::<usize>()
    };
    let rasterized = s.with(|st| {
        let e = &mut st.editor;
        let i = e.selected_drawing_layer();
        assert!(e.rasterize_layer(i));
        assert!(e.current_drawing().unwrap().layers[i].text.is_none());
        e.project.clone()
    });
    let (had, has) = (past(&want), past(&exported(&rasterized)));
    assert!(had > 200 && has.abs_diff(had) < had / 10, "rasterized: {has} of {had}");
}
