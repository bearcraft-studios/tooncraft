//! The box a perspective's corners and a warp's points are fractions of: round what the host holds,
//! each layer's own box turned as the layer is, hidden layers' too, never cut at the page's edge;
//! the camera's rectangle for a symbol drawn through one.

use super::super::*;
use crate::camera::Camera;
use crate::distort::Perspective;
use crate::easing::Easing;
use crate::effects;
use crate::geom::Vec2;
use crate::keyframes::{FLOAT, KeyValue};
use crate::project::Project;
use crate::symbol::SymbolPictures;
use crate::transform::Transform;

const CAP: u32 = 2048;

/// A perspective carrying the whole picture `by` of its box's width to the right.
fn slid(p: &mut Project, by: f32) -> Effect {
    let mut e = Effect::new(p.new_id(), effects::PERSPECTIVE);
    e.kind = EffectKind::Perspective(Perspective { offsets: [Vec2::new(by, 0.0); 4] });
    e
}

/// A layer holding a block `w` × `h` at `(x, y)`.
fn block(p: &mut Project, size: (u32, u32), (x, y, w, h): (i32, i32, u32, u32)) -> DrawingLayer {
    let mut l = p.new_drawing_layer("Block");
    l.pixels = Raster::new(size.0, size.1);
    l.pixels.paste_any(x, y, w, h, &[255; 4].repeat((w * h) as usize));
    l
}

/// Where picture `r` shows ink along row `y`: its first column and one past its last.
fn across(r: &Raster, y: i32) -> (i32, i32) {
    let ink: Vec<i32> = (-200..600).filter(|&x| r.pixel_at(x, y)[3] > 128).collect();
    (ink.first().copied().unwrap_or(0), ink.last().map_or(0, |x| x + 1))
}

/// The scene's first symbol layer shown at `frame` and its effects' picture, drawn on the
/// processor or laid out for the GPU.
fn shown_at(p: &Project, frame: u32, gpu: bool) -> (EffectCache, DrawingLayer) {
    let mut q = p.clone();
    let mut pictures = SymbolPictures::of(&p.file).with_gpu(gpu);
    q.show_symbols(0, None, frame, &mut pictures);
    let mut cache = EffectCache::default();
    cache.update(&q.scenes[0], frame, CAP, &p.file);
    (cache, q.scenes[0].layers[0].drawings[0].layers[0].clone())
}

/// A symbol holding a still foot and, on its second frame alone, an arm reaching farther right;
/// shown in the scene for two frames under a perspective a tenth of the box to the right.
fn waving(p: &mut Project) -> Id {
    let size = (100, 100);
    let foot = block(p, size, (20, 60, 20, 30));
    let arm = block(p, size, (60, 10, 35, 10));
    let (mut feet, mut arms) = (p.new_animation_layer("Feet"), p.new_animation_layer("Arms"));
    let mut d = p.new_drawing(1, 2);
    d.layers = vec![foot];
    feet.drawings = vec![d];
    let mut d = p.new_drawing(2, 1);
    d.layers = vec![arm];
    arms.drawings = vec![d];
    let clip = p.new_symbol("Clip", size, 24, vec![arms, feet]);
    let mut l = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
    l.effects = vec![slid(p, 0.1)];
    let id = l.id;
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.length = 2;
    d.layers = vec![l];
    id
}

/// A held perspective on a symbol drawn through its clip's camera works over the camera's
/// rectangle, where its handles stand: what stands still in the symbol stays still however far
/// what moves beside it reaches. (It worked over the box round the ink: the whole picture jumped.)
#[test]
fn a_symbol_with_a_camera_is_bent_over_the_cameras_rectangle_whatever_moves_in_it() {
    let mut p = Project::new("t", 100, 100, 24);
    let id = waving(&mut p);
    let mut cam = p.new_camera_row((100, 100));
    cam.camera = Some(Camera::new(100, 100));
    p.symbols[0].clip.layers.insert(0, cam);
    for gpu in [false, true] {
        for frame in [1, 2] {
            let (cache, l) = shown_at(&p, frame, gpu);
            assert_eq!(l.content_bounds(), IRect::from_size(100, 100), "the handles' box");
            // (a tenth of 100 pixels to the right)
            assert_eq!(across(cache.get(id).unwrap(), 75), (30, 50), "frame {frame}, gpu {gpu}");
        }
    }
}

/// A perspective on a group of layers, a row or a group of rows works over all it holds, a part
/// reaching past the page whole. (Cut at the page's edge, the box shrank as the part went out, and
/// everything else was pushed the other way.)
#[test]
fn a_group_or_a_row_is_bent_over_all_it_holds_past_the_page_too() {
    let size = (100, 100);
    for host in ["group", "row", "group of rows"] {
        let mut p = Project::new("t", size.0, size.1, 24);
        // from 10 to 30 on the page, and from 80 to 130, past its edge: 120 across
        let (near, far) = (block(&mut p, size, (10, 10, 20, 20)), block(&mut p, size, (80, 60, 50, 20)));
        let half = slid(&mut p, 0.5);
        let mut layers = vec![near, far];
        let id = match host {
            "group" => {
                let mut g = p.new_layer_group("G");
                g.effects.push(half);
                layers.iter_mut().for_each(|l| l.depth = 1);
                layers.insert(0, g);
                layers[0].id
            }
            "row" => {
                p.scenes[0].layers[0].effects.push(half);
                p.scenes[0].layers[0].id
            }
            _ => {
                let mut g = p.new_row_group("Rows");
                g.effects.push(half);
                p.scenes[0].layers[0].depth = 1;
                p.scenes[0].layers.insert(0, g);
                p.scenes[0].layers[0].id
            }
        };
        let clip = &mut p.scenes[0];
        let row = clip.layers.len() - 1;
        clip.layers[row].drawings[0].layers = layers;
        clip.layers[row].drawings[0].settle_groups();
        clip.settle_groups();
        let mut cache = EffectCache::default();
        cache.update(clip, 1, CAP, &FileIds::default());
        // half of 120 to the right
        assert_eq!(across(cache.get(id).unwrap(), 20), (70, 90), "{host}");
    }
}

/// What a perspective carries past the page of a symbol layer is kept, on the processor and in the
/// frame the GPU draws: the layer moved the other way shows it whole. (Carried with its frame, it
/// was cut in a straight line at the page's edge; on the processor a strip past the right and bottom
/// edges stayed clear, as far as the page's last tiles go.)
#[test]
fn a_symbol_bent_past_the_page_keeps_what_lands_there() {
    let mut p = Project::new("t", 100, 100, 24);
    let foot = block(&mut p, (100, 100), (70, 40, 20, 20));
    let mut row = p.new_animation_layer("Row");
    row.drawings[0].layers = vec![foot];
    let clip = p.new_symbol("Clip", (100, 100), 24, vec![row]);
    let mut l = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
    l.effects = vec![slid(&mut p, 1.0)];
    l.transform = Transform { position: Vec2::new(-50.0, 0.0), ..Transform::still_at(Vec2::ZERO) };
    let id = l.id;
    p.scenes[0].layers[0].drawings[0].layers = vec![l];
    for gpu in [false, true] {
        let (cache, _) = shown_at(&p, 1, gpu);
        if let Some(n) = cache.nested(id) {
            assert!(n.area.x1 >= 110, "the frame the GPU draws ends at {}", n.area.x1);
        }
        assert_eq!(cache.nested(id).is_some(), gpu);
        assert_eq!(across(cache.get(id).unwrap(), 50), (90, 110), "gpu {gpu}");
    }
}

/// A perspective keyed at two places near its drawing's end holds the second to the drawing's last
/// frame, and the next drawing takes nothing of it: its first frame shows its own.
#[test]
fn keys_near_a_drawings_end_hold_to_its_last_frame_and_not_past_it() {
    let size = (200, 40);
    let mut p = Project::new("t", size.0, size.1, 24);
    // the first drawing's block keyed from its place to half its width right on the eighth frame of
    // ten; the second's plainly a whole width right, the third's without an effect
    let mut keyed = slid(&mut p, 0.0);
    for k in 0..4 {
        let c = keyed.keyframes.channel_mut(&effects::perspective::channel(true, k), FLOAT).unwrap();
        c.set(4, KeyValue::Float(0.0), &Easing::default());
        c.set(7, KeyValue::Float(0.5), &Easing::default());
    }
    let plain = slid(&mut p, 1.0);
    let mut row = p.new_animation_layer("Row");
    row.drawings.clear();
    for (start, effects) in [(1, vec![keyed]), (11, vec![plain]), (21, Vec::new())] {
        let mut d = p.new_drawing(start, 10);
        d.layers = vec![block(&mut p, size, (40, 10, 20, 20))];
        d.layers[0].effects = effects;
        row.drawings.push(d);
    }
    p.scenes[0].layers = vec![row];
    let clip = &p.scenes[0];
    // (one cache through the frames, as playing keeps it; and back again, as scrubbing does)
    let mut cache = EffectCache::default();
    let frames = [5, 8, 9, 10, 11, 20, 21, 11, 10, 5];
    let shown: Vec<(u32, (i32, i32))> = frames
        .into_iter()
        .map(|f| {
            cache.update(clip, f, CAP, &FileIds::default());
            let l = clip.layers[0].drawings.iter().find(|d| d.covers(f)).map(|d| &d.layers[0]).unwrap();
            (f, across(cache.get(l.id).unwrap_or(&l.pixels), 20))
        })
        .collect();
    let at = |f: u32| match f {
        5 | 21 => (40, 60),
        8..=10 => (50, 70),
        _ => (60, 80),
    };
    assert_eq!(shown, frames.map(|f| (f, at(f))).to_vec());
}

/// The box round a block `(x0, y0, x1, y1)` turned by `turn` about its middle, out to whole pixels.
fn turned_box((x0, y0, x1, y1): (f32, f32, f32, f32), turn: f32) -> IRect {
    let (cx, cy, w, h) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, x1 - x0, y1 - y0);
    let (s, c) = (turn.sin().abs(), turn.cos().abs());
    let (hw, hh) = ((w * c + h * s) / 2.0, (w * s + h * c) / 2.0);
    let whole = |v: f32| v.round() as i32;
    IRect::new(whole((cx - hw).floor()), whole((cy - hh).floor()), whole((cx + hw).ceil()), whole((cy + hh).ceil()))
}

/// A round picture, 40 across about (50, 50).
fn disc(p: &mut Project) -> DrawingLayer {
    let mut l = p.new_drawing_layer("Disc");
    l.pixels = Raster::new(100, 100);
    for y in 30..70i32 {
        let half = (400.0 - (y as f32 + 0.5 - 50.0).powi(2)).max(0.0).sqrt().round() as i32;
        if half > 0 {
            l.pixels.paste_any(50 - half, y, 2 * half as u32, 1, &[255; 4].repeat(2 * half as usize));
        }
    }
    l
}

/// Layer `l` turned an eighth of a turn about (50, 50).
fn turn(l: &mut DrawingLayer) {
    let middle = Vec2::new(50.0, 50.0);
    l.transform = Transform { rotation: std::f32::consts::FRAC_PI_4, ..Transform::still_at(middle) };
}

/// A perspective on a symbol works over the box round its clip's layers' boxes, each turned as its
/// layer is (a turned disc's box is its picture's, turned: 56 across, not 40), hidden layers' too
/// but no hidden row's, grown by what a layer's own effects spread it, and for a symbol in the
/// symbol round what that one holds: the same on the processor, in the frame the GPU draws and for
/// the handles. Where only the picture tells (the clip's paper shows), round its ink.
#[test]
fn a_symbol_is_bent_over_the_box_round_its_layers_boxes() {
    let size = (100, 100);
    let whole = turned_box((30.0, 30.0, 70.0, 70.0), std::f32::consts::FRAC_PI_4);
    assert_eq!(whole, IRect::new(21, 21, 79, 79));
    type Change = fn(&mut Project);
    let cases: [(&str, Change, IRect); 5] = [
        ("a turned disc", |_| {}, whole),
        (
            "a hidden layer",
            |p| {
                let mut far = block(p, (100, 100), (85, 40, 10, 10));
                far.visible = false;
                p.symbols[0].clip.layers[0].drawings[0].layers.push(far);
            },
            IRect::new(21, 21, 95, 79),
        ),
        (
            "a hidden row",
            |p| {
                let mut row = p.new_animation_layer("Hidden");
                row.drawings[0].layers = vec![block(p, (100, 100), (85, 40, 10, 10))];
                row.visible = false;
                p.symbols[0].clip.layers.push(row);
            },
            whole,
        ),
        (
            "a blurred block",
            |p| {
                let mut blurred = block(p, (100, 100), (80, 40, 10, 10));
                let mut blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
                blur.kind = EffectKind::GaussianBlur { radius: 5.0, clip_to_bounds: false };
                blurred.effects = vec![blur];
                p.symbols[0].clip.layers[0].drawings[0].layers.push(blurred);
            },
            IRect::new(21, 21, 95, 79),
        ),
        (
            "its paper",
            |p| {
                let clip = &mut p.symbols[0].clip;
                (clip.background_visible, clip.background_in_symbols, clip.background_infinite) = (true, true, false);
            },
            IRect::new(0, 0, 100, 100),
        ),
    ];
    for nested in [false, true] {
        for (name, change, want) in cases {
            let mut p = Project::new("t", size.0, size.1, 24);
            let mut round = disc(&mut p);
            turn(&mut round);
            let mut row = p.new_animation_layer("Row");
            row.drawings[0].layers = vec![round];
            let mut clip = p.new_symbol("Clip", size, 24, vec![row]);
            change(&mut p);
            if nested {
                let inner = p.new_symbol_layer("Inner", clip, Vec2::ZERO);
                let mut row = p.new_animation_layer("Row");
                row.drawings[0].layers = vec![inner];
                clip = p.new_symbol("Outer", size, 24, vec![row]);
            }
            let mut l = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
            // half the box to the right
            l.effects = vec![slid(&mut p, 0.5)];
            let id = l.id;
            p.scenes[0].layers[0].drawings[0].layers = vec![l];
            let name = format!("{name}, nested {nested}");
            for gpu in [false, true] {
                let (cache, l) = shown_at(&p, 1, gpu);
                assert_eq!(l.bent_over(), want, "{name}, gpu {gpu}: the handles' box");
                let shown = across(cache.get(id).unwrap(), 50);
                // the disc's left edge, half the box to the right of 30 (its paper's: of 0)
                let left = if want.x0 == 0 { 0 } else { 30 } + want.width() as i32 / 2;
                assert!((shown.0 - left).abs() <= 1, "{name}, gpu {gpu}: {shown:?}, not {left}");
                if let Some(n) = cache.nested(id).filter(|_| want.x0 != 0) {
                    assert_eq!(n.over, Some(want), "{name}: the box the GPU takes");
                }
            }
        }
    }
}

/// A perspective put on a symbol already shown is given the symbol's box at the next pass, though
/// what the symbol shows stays; and one on a group or a row takes each layer's box as the handles
/// do, hidden layers' too, made again when a hidden one moves.
#[test]
fn a_bend_put_on_later_and_one_on_a_group_take_the_same_box() {
    let size = (200, 100);
    let mut p = Project::new("t", size.0, size.1, 24);
    let mut round = disc(&mut p);
    turn(&mut round);
    let mut row = p.new_animation_layer("Row");
    row.drawings[0].layers = vec![round];
    let clip = p.new_symbol("Clip", (100, 100), 24, vec![row]);
    let l = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
    p.scenes[0].layers[0].drawings[0].layers = vec![l];
    let mut pictures = SymbolPictures::of(&p.file);
    p.show_symbols(0, None, 1, &mut pictures);
    let shown = |p: &Project| p.scenes[0].layers[0].drawings[0].layers[0].bent_over();
    assert!(shown(&p).width() <= 44, "round its ink: {:?}", shown(&p));
    let half = slid(&mut p, 0.5);
    p.scenes[0].layers[0].drawings[0].layers[0].effects.push(half);
    p.show_symbols(0, None, 1, &mut pictures);
    assert_eq!(shown(&p), IRect::new(21, 21, 79, 79));
    let near = |got: (i32, i32), want: (i32, i32), on_row: bool| {
        assert!((got.0 - want.0).abs() <= 1 && (got.1 - want.1).abs() <= 1, "{got:?}, not {want:?}: row {on_row}");
    };
    // the same symbol and a hidden block in a group, and on a row, under the perspective
    for on_row in [false, true] {
        let mut q = p.clone();
        let half = q.scenes[0].layers[0].drawings[0].layers[0].effects.remove(0);
        let mut far = block(&mut q, size, (90, 40, 21, 10));
        far.visible = false;
        let mut g = q.new_layer_group("G");
        let row = &mut q.scenes[0].layers[0];
        let d = &mut row.drawings[0];
        d.layers.push(far);
        let id = if on_row {
            row.effects.push(half);
            row.id
        } else {
            g.effects.push(half);
            d.layers.iter_mut().for_each(|l| l.depth = 1);
            let id = g.id;
            d.layers.insert(0, g);
            id
        };
        d.settle_groups();
        q.show_symbols(0, None, 1, &mut SymbolPictures::of(&q.file));
        let mut cache = EffectCache::default();
        cache.update(&q.scenes[0], 1, CAP, &q.file);
        // round both: from 21 to 111, half of 90 to the right
        near(across(cache.get(id).unwrap(), 50), (75, 115), on_row);
        // the hidden one moved 20 farther: half of 110
        let layers = &mut q.scenes[0].layers[0].drawings[0].layers;
        let far = layers.last_mut().unwrap();
        far.transform = Transform { position: Vec2::new(20.0, 0.0), ..Transform::still_at(Vec2::ZERO) };
        cache.update(&q.scenes[0], 1, CAP, &q.file);
        near(across(cache.get(id).unwrap(), 50), (85, 125), on_row);
    }
}

/// A picture as its file keeps it is bent over the file's crop, which may lie round the ink; once
/// painted on, over its ink.
#[test]
fn a_files_picture_is_bent_over_the_files_crop() {
    use crate::raster::PackedSource;
    // 40 × 20 at (20, 10), only its middle 20 × 10 painted
    let mut px = vec![0u8; 40 * 20 * 4];
    for y in 5..15 {
        px[(y * 40 + 10) * 4..(y * 40 + 30) * 4].fill(255);
    }
    let texture = crate::texture::Texture { width: 40, height: 20, pixels: px };
    let bytes = Arc::new(crate::texture::encode(&texture).unwrap());
    let mut p = Project::new("t", 200, 40, 24);
    let half = slid(&mut p, 0.5);
    let l = &mut p.scenes[0].layers[0].drawings[0].layers[0];
    l.pixels = Raster::packed(200, 40, PackedSource { bytes, at: (20, 10), area: (40, 20) });
    l.effects.push(half);
    let id = l.id;
    let shown = |p: &Project| {
        let mut cache = EffectCache::default();
        cache.update(&p.scenes[0], 1, CAP, &FileIds::default());
        across(cache.get(id).unwrap(), 20)
    };
    assert_eq!(shown(&p), (50, 70));
    let l = &mut p.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!(l.bent_over(), IRect::new(20, 10, 60, 30));
    l.pixels.paste_any(30, 15, 1, 1, &[255; 4]);
    assert_eq!(l.bent_over(), IRect::new(30, 15, 50, 25));
    assert_eq!(shown(&p), (40, 60));
}
