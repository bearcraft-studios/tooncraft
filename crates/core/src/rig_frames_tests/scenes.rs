//! Projects shaped as two testers' (made here, nothing of theirs): a talking character whose mouth
//! is a symbol of a dozen drawings with a marker on each, its Time keyed to another marker every
//! few frames (lip-sync), and an animation of many hand-drawn rows, such characters, effects, a
//! camera and sound. Built with the engine alone, so the desktop's tests take this file in too.

use tooncraft_engine::audio::{Pcm, Sound, SoundType, wav};
use tooncraft_engine::brush::{LineCap, LineJoin};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{Effect, EffectKind};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{FLOAT, KeyValue, ROTATION, SCALE_X, SCALE_Y};
use tooncraft_engine::markers::{self, FrameMarker};
use tooncraft_engine::project::{AnimationLayer, Drawing, Id, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::vector::{VectorArt, VectorShape};

/// The canvas of every scene here.
pub const CANVAS: (u32, u32) = (1920, 1080);
/// How many mouths the mouth symbol holds, a marker on each.
pub const MOUTHS: u32 = 14;
/// How many frames a mouth shows before the next.
pub const MOUTH_HELD: u32 = 3;

/// Where the mouth's middle is on the canvas.
const MOUTH_AT: (f32, f32) = (960.0, 560.0);

/// An ellipse of `rgb` round `(cx, cy)`, `rx` and `ry` across and down, on a clear canvas: filled,
/// or (`ring` wide) its outline alone; its edge smooth. `grain`: its strength varied pixel by pixel
/// as a textured brush lays it (it packs as a drawn picture does, not as a flat one).
pub fn ellipse([cx, cy]: [f32; 2], [rx, ry]: [f32; 2], rgb: [u8; 3], ring: Option<f32>, grain: bool) -> Raster {
    let (w, h) = CANVAS;
    let mut r = Raster::new(w, h);
    let (x0, y0) = ((cx - rx - 2.0).max(0.0) as u32, (cy - ry - 2.0).max(0.0) as u32);
    let (x1, y1) = (((cx + rx + 3.0) as u32).min(w), ((cy + ry + 3.0) as u32).min(h));
    if x1 <= x0 || y1 <= y0 {
        return r;
    }
    let (bw, bh) = (x1 - x0, y1 - y0);
    let mut px = vec![0u8; bw as usize * bh as usize * 4];
    let least = rx.min(ry);
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((x0 + i as u32 % bw) as f32 + 0.5, (y0 + i as u32 / bw) as f32 + 0.5);
        let d = (1.0 - (((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt()) * least;
        let mut a = d.clamp(0.0, 1.0);
        if let Some(wide) = ring {
            a = a.min((wide - d).clamp(0.0, 1.0));
        }
        if grain && a > 0.0 {
            let n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
            a *= 0.75 + 0.25 * ((n.wrapping_mul(0xC2B2_AE3D) >> 24) as f32 / 255.0);
        }
        *p = [rgb[0], rgb[1], rgb[2], 255].map(|c| (f32::from(c) * a).round() as u8);
    }
    r.paste(x0 as i32, y0 as i32, bw, bh, &px);
    r
}

/// Drawing `d`'s layers: `pictures`, the top one first.
fn layers_of(p: &mut Project, d: &mut Drawing, pictures: Vec<Raster>) {
    d.layers = pictures
        .into_iter()
        .enumerate()
        .map(|(i, pixels)| {
            let mut l = p.new_drawing_layer(&format!("Layer {}", i + 1));
            l.pixels = pixels;
            l
        })
        .collect();
}

/// Mouth `k`: its line, its teeth and its inside, wider and taller by turns.
fn mouth(k: u32) -> Vec<Raster> {
    let (cx, cy) = MOUTH_AT;
    let (rx, ry) = (110.0 + 8.0 * (k % 5) as f32, 22.0 + 9.0 * (k % 7) as f32);
    vec![
        ellipse([cx, cy], [rx + 6.0, ry + 6.0], [30, 10, 15], Some(7.0), false),
        ellipse([cx, cy - ry * 0.4], [rx * 0.8, ry * 0.3], [250, 250, 245], None, false),
        ellipse([cx, cy], [rx, ry], [120 + k as u8, 20, 40], None, false),
    ]
}

/// The mouth symbol: a row of [`MOUTHS`] one-frame drawings of three pictures each, a marker on
/// each.
pub fn mouth_symbol(p: &mut Project) -> Id {
    let mut row = p.new_animation_layer("Mouths");
    row.drawings = (0..MOUTHS)
        .map(|k| {
            let mut d = p.new_drawing(k + 1, 1);
            layers_of(p, &mut d, mouth(k));
            d
        })
        .collect();
    let id = p.new_symbol("Mouth", CANVAS, 24, vec![row]);
    if let Some(s) = p.symbol_mut(id) {
        s.clip.markers =
            (1..=MOUTHS).map(|f| FrameMarker { comment: format!("Mouth {f}"), ..FrameMarker::at(f) }).collect();
    }
    id
}

/// The marker picked `n`th as the character talks.
pub fn said(n: u32) -> u32 {
    (n * 5 + n / 3) % MOUTHS
}

/// A row of one drawing over `frames` frames showing symbol `clip`, its Time keyed to another marker
/// every [`MOUTH_HELD`] frames as Select From Markers' picks key it.
fn talking_row(p: &mut Project, name: &str, clip: Id, frames: u32) -> AnimationLayer {
    let mut row = p.new_animation_layer(name);
    let mut d = p.new_drawing(1, frames);
    let mut l = p.new_symbol_layer(name, clip, Vec2::new(MOUTH_AT.0, MOUTH_AT.1));
    let list = p.symbol(clip).map(|s| s.clip.markers.clone()).unwrap_or_default();
    for n in 0..frames.div_ceil(MOUTH_HELD) {
        if let Some(m) = list.get(said(n) as usize) {
            markers::pick(&mut l.keyframes, i64::from(n * MOUTH_HELD), m);
        }
    }
    d.layers = vec![l];
    row.drawings = vec![d];
    row
}

/// A row of one drawing of `pictures` over `frames` frames, `depth` deep in groups.
fn still(p: &mut Project, name: &str, frames: u32, depth: usize, pictures: Vec<Raster>) -> AnimationLayer {
    let mut row = p.new_animation_layer(name);
    row.depth = depth;
    let mut d = p.new_drawing(1, frames);
    layers_of(p, &mut d, pictures);
    row.drawings = vec![d];
    row
}

/// Where an effect goes in [`talking`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// The mouth's own symbol layer.
    Mouth,
    /// The group of rows holding the face (the mouth in it).
    Face,
    /// The symbol layer showing the whole character (in a scene made so).
    Character,
}

/// The character's rows over `frames` frames, top first: the face (a group of the mouth, the eyes,
/// the hair and the head), the arms and the body.
fn character(p: &mut Project, frames: u32, grain: bool) -> Vec<AnimationLayer> {
    let mouths = mouth_symbol(p);
    let mut mouth = talking_row(p, "Mouth", mouths, frames);
    mouth.depth = 1;
    let line = [25, 15, 20];
    let mut rows = vec![p.new_row_group("Face"), mouth];
    rows.push(still(
        p,
        "Eyes",
        frames,
        1,
        vec![
            ellipse([830.0, 400.0], [60.0, 40.0], line, None, grain),
            ellipse([1090.0, 400.0], [60.0, 40.0], line, None, grain),
        ],
    ));
    rows.push(still(
        p,
        "Hair",
        frames,
        1,
        vec![
            ellipse([960.0, 190.0], [330.0, 150.0], line, Some(6.0), grain),
            ellipse([960.0, 190.0], [330.0, 150.0], [90, 50, 30], None, grain),
        ],
    ));
    rows.push(still(
        p,
        "Head",
        frames,
        1,
        vec![
            ellipse([960.0, 430.0], [330.0, 330.0], line, Some(6.0), grain),
            ellipse([1040.0, 470.0], [240.0, 270.0], [225, 180, 150], None, grain),
            ellipse([960.0, 430.0], [330.0, 330.0], [245, 205, 175], None, grain),
        ],
    ));
    for (name, x) in [("Arm left", 560.0), ("Arm right", 1360.0)] {
        rows.push(still(
            p,
            name,
            frames,
            0,
            vec![
                ellipse([x, 900.0], [110.0, 260.0], line, Some(6.0), grain),
                ellipse([x, 900.0], [110.0, 260.0], [60, 90, 160], None, grain),
            ],
        ));
    }
    rows.push(still(
        p,
        "Body",
        frames,
        0,
        vec![
            ellipse([960.0, 1000.0], [420.0, 300.0], line, Some(6.0), grain),
            ellipse([960.0, 1000.0], [420.0, 300.0], [70, 110, 190], None, grain),
        ],
    ));
    rows
}

/// A background over `frames` frames: two pictures filling the canvas.
fn background(p: &mut Project, frames: u32) -> AnimationLayer {
    let (w, h) = (CANVAS.0 as f32, CANVAS.1 as f32);
    let hills = ellipse([w / 2.0, h * 1.3], [w * 0.8, h * 0.7], [80, 150, 90], None, true);
    let sky = ellipse([w / 2.0, h / 2.0], [w * 1.5, h * 1.5], [170, 210, 245], None, false);
    still(p, "Background", frames, 0, vec![hills, sky])
}

/// The character talking for `frames` frames over a background: its rows in the scene, or
/// (`as_symbol`) in a symbol of their own the scene shows, rocking a little on keys; with the effect
/// `fx` gives where it says.
pub fn talking(frames: u32, as_symbol: bool, fx: Option<(On, EffectKind)>) -> Project {
    let mut p = Project::new("talking", CANVAS.0, CANVAS.1, 24);
    let rows = character(&mut p, frames, false);
    let mut rows = if as_symbol {
        let whole = p.new_symbol("Character", CANVAS, 24, rows);
        if let Some(s) = p.symbol_mut(whole) {
            s.clip.settle_groups();
        }
        let mut row = p.new_animation_layer("Character");
        let mut d = p.new_drawing(1, frames);
        let mut l = p.new_symbol_layer("Character", whole, Vec2::new(960.0, 900.0));
        if let Some(turn) = l.keyframes.channel_mut(ROTATION, FLOAT) {
            for k in 0..=frames / 12 {
                let angle = if k % 2 == 0 { -1.5 } else { 1.5 };
                turn.set(i64::from(12 * k), KeyValue::Float(angle), &Easing::default());
            }
        }
        d.layers = vec![l];
        row.drawings = vec![d];
        vec![row]
    } else {
        rows
    };
    rows.push(background(&mut p, frames));
    if let Some((on, kind)) = fx {
        let effect = Effect { kind, ..Effect::new(p.new_id(), tooncraft_engine::effects::GAUSSIAN_BLUR) };
        let host = match on {
            On::Face | On::Character => rows.first_mut(),
            On::Mouth => rows.get_mut(1),
        };
        if let Some(row) = host {
            let layer = row.drawings.first_mut().and_then(|d| d.layers.first_mut());
            match (on, layer) {
                (On::Mouth | On::Character, Some(l)) => l.effects.push(effect),
                _ => row.effects.push(effect),
            }
        }
    }
    if let Some(scene) = p.scenes.first_mut() {
        scene.layers = rows;
        scene.settle_groups();
    }
    p
}

/// What the hand-drawn rows of [`animation`] hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// Pixel pictures of a textured brush.
    Pixels,
    /// Vector lines and fills.
    Lines,
}

/// An animated figure's drawing `k` on vector layers: forty lines of sixty points and eight fills.
fn vector_figure(p: &mut Project, d: &mut Drawing, row: u32, k: u32) {
    let (cx, cy) = (500.0 + 130.0 * row as f32 + 6.0 * (k % 9) as f32, 540.0);
    let t = k as f32 * 0.37;
    let curve = |i: u32, n: u32, rx: f32, ry: f32| -> Vec<Vec2> {
        (0..n)
            .map(|j| {
                let a = std::f32::consts::TAU * j as f32 / n as f32 * 0.8 + i as f32 + t * 0.1;
                let r = 1.0 + 0.15 * (3.0 * a + t).sin();
                Vec2::new(cx + rx * r * a.cos(), cy + ry * r * a.sin())
            })
            .collect()
    };
    let lines: Vec<VectorShape> = (0..40)
        .map(|i| {
            let (rx, ry) = (40.0 + 7.0 * i as f32, 60.0 + 9.0 * i as f32);
            VectorShape::stroked(
                &curve(i, 60, rx, ry),
                Rgba::from_rgb_hex(0x20_1018),
                4.0,
                LineCap::Round,
                LineJoin::Round,
            )
        })
        .collect();
    let fills: Vec<VectorShape> = (0..8u32)
        .map(|i| {
            let (rx, ry) = (60.0 + 32.0 * i as f32, 80.0 + 42.0 * i as f32);
            VectorShape::filled(&[curve(i * 3, 60, rx, ry)], Rgba::from_rgb_hex(0x40_6080 + 0x0C_0A08 * i))
        })
        .collect();
    d.layers = [("Lines", lines), ("Fills", fills)]
        .into_iter()
        .map(|(name, shapes)| {
            let mut l = p.new_vector_layer(name);
            l.vector = Some(VectorArt { shapes: shapes.into() });
            l.redraw();
            l
        })
        .collect();
}

/// How long [`animation`] is, what it holds and how much of it.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub frames: u32,
    /// Hand-drawn rows, a drawing every two frames.
    pub rows: u32,
    pub drawn: Drawn,
    /// Talking characters, each a symbol holding the mouth's.
    pub characters: u32,
    /// Whether the rows, a character and a group have effects.
    pub effects: bool,
    /// Rows of sound, pieces of a second and a half one after another.
    pub sounds: u32,
}

/// An animation of many rows drawn on twos, characters, a camera moving in, effects (a shadow
/// under a row and a character, a glow's blur on a still row, a group's colours adjusted) and sound.
pub fn animation(size: Size) -> Project {
    let Size { frames, rows: count, drawn, characters, effects, sounds } = size;
    let mut p = Project::new("animation", CANVAS.0, CANVAS.1, 24);
    let mut camera = p.new_camera_row(CANVAS);
    for channel in [SCALE_X, SCALE_Y] {
        if let Some(keys) = camera.keyframes.channel_mut(channel, FLOAT) {
            keys.set(0, KeyValue::Float(1.0), &Easing::default());
            keys.set(i64::from(frames - 1), KeyValue::Float(0.85), &Easing::default());
        }
    }
    let mut out = vec![camera];
    let effect = |p: &mut Project, kind: EffectKind| Effect {
        kind,
        ..Effect::new(p.new_id(), tooncraft_engine::effects::GAUSSIAN_BLUR)
    };
    let shadow = || EffectKind::new(tooncraft_engine::effects::DROP_SHADOW);
    for c in 0..characters {
        let inside = character(&mut p, frames, true);
        let whole = p.new_symbol(&format!("Character {c}"), CANVAS, 24, inside);
        if let Some(s) = p.symbol_mut(whole) {
            s.clip.settle_groups();
        }
        let name = format!("Character {c}");
        let mut row = p.new_animation_layer(&name);
        let mut d = p.new_drawing(1, frames);
        let mut l = p.new_symbol_layer(&name, whole, Vec2::new(960.0, 900.0));
        l.transform.position = Vec2::new(480.0 + 900.0 * c as f32, 760.0);
        l.transform.scale = Vec2::new(0.6, 0.6);
        if effects && c == 0 {
            l.effects.push(effect(&mut p, shadow()));
        }
        d.layers = vec![l];
        row.drawings = vec![d];
        out.push(row);
    }
    let mut group = p.new_row_group("Figures");
    if effects {
        let kind = EffectKind::Adjustments { hue: 0.0, saturation: 0.1, brightness: 0.05, contrast: 0.05 };
        group.effects.push(effect(&mut p, kind));
    }
    out.push(group);
    for r in 0..count {
        let mut row = p.new_animation_layer(&format!("Figure {r}"));
        row.depth = usize::from(r < count / 2);
        // twelve pictures of each, shown round and round by drawings of their own
        let made: Vec<Vec<Raster>> = if drawn == Drawn::Lines {
            Vec::new()
        } else {
            (0..12u32)
                .map(|k| {
                    let at = [420.0 + 130.0 * r as f32 + 7.0 * k as f32, 560.0 + 5.0 * (k % 4) as f32];
                    let rgb = [60 + 20 * r as u8, 90 + 8 * k as u8, 150];
                    vec![
                        ellipse(at, [240.0, 340.0], [30, 20, 25], Some(8.0), true),
                        ellipse(at, [240.0, 340.0], rgb, None, true),
                    ]
                })
                .collect()
        };
        row.drawings = (0..frames / 2)
            .map(|k| {
                let mut d = p.new_drawing(2 * k + 1, 2);
                match made.get(k as usize % 12) {
                    Some(pictures) => layers_of(&mut p, &mut d, pictures.clone()),
                    None => vector_figure(&mut p, &mut d, r, k),
                }
                d
            })
            .collect();
        if effects && r + 1 == count {
            row.effects.push(effect(&mut p, shadow()));
        }
        out.push(row);
    }
    if effects {
        let mut glow = still(
            &mut p,
            "Glow",
            frames,
            0,
            vec![ellipse([1500.0, 250.0], [260.0, 160.0], [255, 240, 180], None, true)],
        );
        glow.effects.push(effect(&mut p, EffectKind::GaussianBlur { radius: 24.0, clip_to_bounds: false }));
        out.push(glow);
    }
    out.push(background(&mut p, frames));
    for s in 0..sounds {
        let id = p.new_id();
        let samples: Vec<i16> =
            (0..44_100 * 3 / 2).map(|n| ((n as f32 * 0.03 * (s + 1) as f32).sin() * 6000.0) as i16).collect();
        let pcm = Pcm { rate: 44_100, channels: 1, samples: samples.into() };
        p.sounds.push(Sound::new(id, &format!("Line {s}"), SoundType::Wav, wav::encode(&pcm)));
        let mut row = p.new_sound_row(&format!("Voice {s}"), id, 1, 36.min(frames));
        for k in 1..frames / 36 {
            let piece = p.new_sound_drawing(&format!("Voice {s}"), id, 36 * k + 1, 36);
            row.drawings.push(piece);
        }
        out.push(row);
    }
    if let Some(scene) = p.scenes.first_mut() {
        scene.layers = out;
        scene.settle_groups();
    }
    p
}
