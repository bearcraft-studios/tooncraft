//! Effects on a paused frame, drawn on a GPU (skipped where there is none): a tester's scene (a
//! group of rows with a blur, or adjustments, over a nested group of drawings on twos, over a
//! still row) drawn as the canvas draws it, by one renderer kept from frame to frame, paused on a
//! frame, paused after playing and after Extend; each paused frame against a fresh session's
//! first frame of the same. Effects show on a paused frame under the tools that work with them
//! (the transform tool); the brush shows the layers as they are.

use tooncraft_engine::effects::{ADJUSTMENTS, Effect, EffectKind, GAUSSIAN_BLUR};
use tooncraft_engine::project::{AnimationLayer, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;
use tooncraft_gpu::{Gpu, Renderer, wgpu};

use crate::Session;
use crate::editor::Tool;

/// The canvas's side (and the view's, at one pixel a unit), and the scene's frames.
const SIDE: u32 = 128;
const FRAMES: u32 = 8;

/// A `SIDE`² picture with `[x, y, w, h]` painted `rgba`.
fn square([x, y, w, h]: [u32; 4], rgba: [u8; 4]) -> Raster {
    let mut r = Raster::new(SIDE, SIDE);
    r.paste(x as i32, y as i32, w, h, &rgba.repeat((w * h) as usize));
    r
}

/// The tester's scene: "Flashbang", a group of rows with `fx`, holding "Group", a group holding
/// "Dean", drawn on twos (a square moving right every other frame); under them "Back", one
/// drawing on every frame.
fn scene(fx: impl Fn(&mut Project) -> Effect) -> Project {
    let mut p = Project::new("fx", SIDE, SIDE, 24);
    let mut flash = p.new_row_group("Flashbang");
    let effect = fx(&mut p);
    flash.effects.push(effect);
    let mut group = p.new_row_group("Group");
    group.depth = 1;
    let mut dean = p.new_animation_layer("Dean");
    dean.depth = 2;
    dean.drawings = (0..FRAMES / 2)
        .map(|k| {
            let mut d = p.new_drawing(2 * k + 1, 2);
            d.layers[0].pixels = square([20 + 12 * k, 40, 40, 40], [230, 30, 30, 255]);
            d
        })
        .collect();
    let mut back: AnimationLayer = p.new_animation_layer("Back");
    let mut d = p.new_drawing(1, FRAMES);
    d.layers[0].pixels = square([0, 90, SIDE, 30], [20, 60, 200, 255]);
    back.drawings = vec![d];
    p.scenes[0].layers = vec![flash, group, dean, back];
    p.scenes[0].settle_groups();
    p
}

fn blur(p: &mut Project) -> Effect {
    let mut fx = Effect::new(p.new_id(), GAUSSIAN_BLUR);
    fx.kind = EffectKind::GaussianBlur { radius: 12.0, clip_to_bounds: false };
    fx
}

fn adjustments(p: &mut Project) -> Effect {
    let mut fx = Effect::new(p.new_id(), ADJUSTMENTS);
    fx.kind = EffectKind::Adjustments { hue: 0.5, saturation: -0.6, brightness: 0.2, contrast: -0.3 };
    fx
}

/// The canvas as drawn on a GPU: a session drawn into a `SIDE`² view by one renderer.
struct Canvas<'g> {
    gpu: &'g Gpu,
    target: wgpu::Texture,
}

impl<'g> Canvas<'g> {
    fn new(gpu: &'g Gpu) -> Canvas<'g> {
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx test target"),
            size: wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Canvas { gpu, target }
    }

    fn renderer(&self) -> Renderer {
        Renderer::new(&self.gpu.device, wgpu::TextureFormat::Rgba8Unorm)
    }

    /// Draws `s`'s frame with `r` and reads the canvas back.
    fn draw(&self, s: &Session, r: &mut Renderer) -> Vec<u8> {
        let view = self.target.create_view(&wgpu::TextureViewDescriptor::default());
        let commands = s.render(r, &self.gpu.device, &self.gpu.queue, &view, (SIDE, SIDE));
        self.gpu.queue.submit([commands]);
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
        r.read_canvas(self.gpu).expect("the canvas read back")
    }

    /// What a fresh session shows of `p` at `frame` with `tool` in hand, the FX switch `fx`: its
    /// first frame, drawn by a renderer of its own.
    fn fresh(&self, p: &Project, frame: u32, tool: Tool, fx: bool) -> Vec<u8> {
        let s = session(p.clone(), tool);
        s.with(|st| {
            st.editor.set_effects_enabled(fx);
            st.editor.go_to_frame(frame);
        });
        let mut r = self.renderer();
        self.draw(&s, &mut r)
    }
}

/// A session on `p` with `tool` in hand, its view the canvas's size at one pixel a unit.
fn session(p: Project, tool: Tool) -> std::sync::Arc<Session> {
    let s = Session::new();
    s.with(|st| {
        st.editor.open(p, &EditState::default());
        st.editor.tap_tool(tool);
    });
    s.set_viewport(SIDE as f32, SIDE as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
    s
}

/// The most two pictures' channels differ by, and how many pixels differ by more than 2.
fn difference(a: &[u8], b: &[u8]) -> (u8, usize) {
    let most = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    let pixels =
        a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 2)).count();
    (most, pixels)
}

/// Plays `s` from its frame for `frames` frames, each drawn by `r`, and pauses; the frame paused on.
fn play_and_pause(canvas: &Canvas<'_>, s: &Session, r: &mut Renderer, frames: u32) -> u32 {
    s.with(|st| st.editor.play_pause(0.0));
    for k in 1..=frames {
        s.with(|st| st.editor.tick(f64::from(k) / 24.0 + 0.001));
        let _ = canvas.draw(s, r);
    }
    s.with(|st| {
        st.editor.play_pause(f64::from(frames) / 24.0 + 0.01);
        st.editor.frame()
    })
}

/// The tester's scene with each effect, the transform tool in hand, one renderer kept throughout:
/// a paused frame, the frame paused on after playing (drawn twice, as an idle canvas draws it
/// again), and after Extend on "Dean" (and played and paused once more) each show what a fresh
/// session shows there with effects on, within 2 a channel, and the effect shows (that differs
/// from the same with effects off).
#[test]
fn a_paused_frame_shows_a_groups_effects_as_a_fresh_one_does() {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let canvas = Canvas::new(&gpu);
    let mut failed = Vec::new();
    for (name, fx) in [("blur", blur as fn(&mut Project) -> Effect), ("adjustments", adjustments)] {
        let p = scene(fx);
        let s = session(p.clone(), Tool::Pointer);
        let mut r = canvas.renderer();
        let mut check = |when: &str, got: Vec<u8>| {
            let (project, frame) = s.with(|st| (st.editor.project.clone(), st.editor.frame()));
            let want = canvas.fresh(&project, frame, Tool::Pointer, true);
            let plain = canvas.fresh(&project, frame, Tool::Pointer, false);
            let (most, pixels) = difference(&got, &want);
            let (shows, _) = difference(&want, &plain);
            println!(
                "{name}, {when} (frame {frame}): {pixels} pixels off a fresh frame by up to {most}; the effect changes up to {shows}"
            );
            assert!(shows > 20, "{name}: the effect changes nothing to see at frame {frame}");
            if most > 2 {
                failed.push(format!("{name}, {when} (frame {frame}): {pixels} pixels off by up to {most}"));
            }
        };
        // paused on frame 3, gone to from frame 1
        let _ = canvas.draw(&s, &mut r);
        s.with(|st| st.editor.go_to_frame(3));
        check("gone to", canvas.draw(&s, &mut r));
        // played on and paused
        let _ = play_and_pause(&canvas, &s, &mut r, 3);
        check("paused after playing", canvas.draw(&s, &mut r));
        check("drawn again paused", canvas.draw(&s, &mut r));
        // Extend on "Dean" at the frame paused on, then played and paused again
        s.with(|st| {
            st.editor.select_layer(2);
            assert!(st.editor.extend_drawing(), "Extend on Dean");
        });
        check("after Extend", canvas.draw(&s, &mut r));
        let _ = play_and_pause(&canvas, &s, &mut r, 2);
        check("paused after Extend and playing", canvas.draw(&s, &mut r));
    }
    assert!(failed.is_empty(), "paused frames unlike a fresh one:\n{}", failed.join("\n"));
}

/// With the brush in hand the canvas shows the layers as they are on a paused frame (the brush
/// doesn't work with effects), as a fresh session with effects off does; while playing, and with
/// the transform tool picked after, it shows them with their effects.
#[test]
fn the_brush_shows_a_paused_frame_without_effects() {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let canvas = Canvas::new(&gpu);
    let p = scene(blur);
    let s = session(p.clone(), Tool::Brush);
    let mut r = canvas.renderer();
    s.with(|st| st.editor.go_to_frame(3));
    let paused = canvas.draw(&s, &mut r);
    let (most, _) = difference(&paused, &canvas.fresh(&p, 3, Tool::Pointer, false));
    assert!(most <= 2, "the brush's paused frame is off the layers as they are by {most}");
    // playing: shown whatever the tool
    s.with(|st| {
        st.editor.play_pause(0.0);
        st.editor.tick(1.0 / 24.0 + 0.001);
    });
    let frame = s.with(|st| st.editor.frame());
    let playing = canvas.draw(&s, &mut r);
    let (most, _) = difference(&playing, &canvas.fresh(&p, frame, Tool::Pointer, true));
    assert!(most <= 2, "a played frame under the brush is off the frame with effects by {most}");
    s.with(|st| st.editor.play_pause(0.1));
    // the transform tool picked: effects show
    s.with(|st| st.editor.tap_tool(Tool::Pointer));
    let frame = s.with(|st| st.editor.frame());
    let shown = canvas.draw(&s, &mut r);
    let (most, _) = difference(&shown, &canvas.fresh(&p, frame, Tool::Pointer, true));
    assert!(most <= 2, "the transform tool's paused frame is off the frame with effects by {most}");
}
