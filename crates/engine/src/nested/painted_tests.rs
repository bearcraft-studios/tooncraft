//! The box round what a symbol's frame paints told from the pictures it lays (see
//! [`Nested::painted_on`]): the one its picture drawn on the processor has.

use super::*;
use crate::effects::{Effect, EffectKind};
use crate::project::{AnimationLayer, Project};
use crate::raster::Raster;
use crate::symbol::SymbolPictures;

const CLIP: (u32, u32) = (200, 150);

/// A run of numbers from `seed`, the same each time.
struct Dice(u32);

impl Dice {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % n.max(1)
    }
}

/// A picture of a few soft dots and blocks well inside a [`CLIP`] canvas, some of its pixels clear
/// though its tiles are there.
fn dots(dice: &mut Dice) -> Raster {
    let mut r = Raster::new(CLIP.0, CLIP.1);
    for _ in 0..=dice.below(3) {
        let (w, h) = (1 + dice.below(30), 1 + dice.below(30));
        let (x, y) = (50 + dice.below(70), 40 + dice.below(40));
        let a = [0u8, 1, 90, 255][dice.below(4) as usize];
        r.paste(x as i32, y as i32, w, h, &[a / 2, a / 3, a, a].repeat((w * h) as usize));
    }
    r
}

/// A row of one drawing of one to three layers of [`dots`], each moved, turned, scaled or left.
fn row(p: &mut Project, dice: &mut Dice) -> AnimationLayer {
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    d.layers = (0..=dice.below(2))
        .map(|_| {
            let mut l = p.new_drawing_layer("Layer");
            l.pixels = dots(dice);
            let t = &mut l.transform;
            (t.pivot, t.position) = (Some(Vec2::new(100.0, 75.0)), Vec2::new(100.0, 75.0));
            match dice.below(4) {
                0 => t.position = Vec2::new(100.0 + dice.below(9) as f32 - 4.3, 75.0 + dice.below(9) as f32 - 4.0),
                1 => t.rotation = dice.below(600) as f32 / 100.0,
                2 => t.scale = Vec2::new(0.4 + dice.below(80) as f32 / 100.0, 0.7),
                _ => {}
            }
            l
        })
        .collect();
    row.drawings = vec![d];
    row
}

/// Frame 1 of symbol `clip` of `p` shown on a canvas `canvas`: laid out, with the picture drawn when
/// read.
fn shown(p: &mut Project, clip: u64, canvas: (u32, u32)) -> DrawingLayer {
    let mut holder = p.new_animation_layer("Holder");
    let mut d = p.new_drawing(1, 1);
    d.layers = vec![p.new_symbol_layer("Symbol", clip, Vec2::ZERO)];
    holder.drawings = vec![d];
    p.scenes[0].layers = vec![holder];
    (p.width, p.height) = canvas;
    let mut pictures = SymbolPictures::default().with_gpu(true);
    p.show_symbols(0, None, 1, &mut pictures);
    p.scenes[0].layers[0].drawings[0].layers[0].clone()
}

/// Many clips of rows laid as they come (moved, turned and scaled layers, symbols in symbols, colour
/// adjustments, runs clipped to the row under them): told from the pictures, the box is the one the
/// picture drawn has, and nothing is drawn for it but a layer turned past the others; where it isn't
/// told (something see-through or erased, a run on a hidden base) the picture still tells.
#[test]
fn a_symbols_painted_box_told_from_its_pictures_is_the_one_drawn() {
    let mut dice = Dice(5);
    let (mut told, mut asked) = (0, 0);
    for k in 0..240u32 {
        let mut p = Project::new("t", CLIP.0, CLIP.1, 24);
        let mut rows: Vec<AnimationLayer> = (0..1 + dice.below(4)).map(|_| row(&mut p, &mut dice)).collect();
        let mut plain = true;
        match k % 8 {
            // a symbol in it, turned in half of them
            1 | 2 => {
                let inside = vec![row(&mut p, &mut dice), row(&mut p, &mut dice)];
                let inner = p.new_symbol("Inner", CLIP, 24, inside);
                let mut l = p.new_symbol_layer("Inner", inner, Vec2::new(100.0, 75.0));
                l.transform.rotation = if k % 8 == 1 { 0.0 } else { 0.4 };
                let last = rows.last_mut().unwrap();
                last.drawings[0].layers.insert(0, l);
            }
            // its colours adjusted
            3 => {
                let kind = EffectKind::Adjustments { hue: 0.2, saturation: 0.3, brightness: -0.2, contrast: 0.4 };
                let fx = Effect { kind, ..Effect::new(p.new_id(), crate::effects::GAUSSIAN_BLUR) };
                rows[0].drawings[0].layers[0].effects.push(fx);
            }
            // the top rows kept to the one under them
            4 if rows.len() > 1 => {
                let under = rows.len() - 1;
                rows[..under].iter_mut().for_each(|r| r.masking.clipped = true);
            }
            // not told: see-through, or erased
            5 => {
                rows[0].drawings[0].layers[0].opacity = 0.4;
                plain = false;
            }
            6 => {
                rows[0].drawings[0].layers[0].blend = crate::blending::Blend::Mode(BlendMode::Erase);
                plain = false;
            }
            _ => {}
        }
        let clip = p.new_symbol("Clip", CLIP, 24, rows);
        let canvas = if k % 3 == 0 { (260, 190) } else { CLIP };
        let l = shown(&mut p, clip, canvas);
        let Some(n) = of(&l) else { panic!("{k}: no frame laid out") };
        let page = IRect::from_size(canvas.0, canvas.1);
        let said = n.painted_on(page, &mut |part| part.pixels.content_bounds());
        assert!(l.pixels.is_undrawn(), "{k}: its picture was drawn for it");
        let drawn = l.pixels.painted_bounds();
        if let Some(b) = said {
            let same = b == drawn || (b.is_empty() && drawn.is_empty());
            assert!(same, "{k}: {b:?} told, {drawn:?} drawn");
            told += 1;
        }
        asked += usize::from(plain);
    }
    println!("told {told} of the {asked} nothing stands in the way of (240 in all)");
    assert!(told >= asked * 9 / 10, "told {told} of {asked}");
}

/// What lies past the page isn't told from the pictures (their boxes cut at the page may not be what
/// shows on it), nor what a paper fills.
#[test]
fn a_symbols_painted_box_past_the_page_is_left_to_its_picture() {
    let mut p = Project::new("t", CLIP.0, CLIP.1, 24);
    let mut row = p.new_animation_layer("Row");
    row.drawings[0].layers[0].pixels.paste(150, 100, 40, 30, &[255; 40 * 30 * 4]);
    let clip = p.new_symbol("Clip", CLIP, 24, vec![row]);
    let l = shown(&mut p, clip, (170, 120));
    let n = of(&l).unwrap();
    let mut ink = |part: &NestedPart| part.pixels.content_bounds();
    assert_eq!(n.painted_on(IRect::from_size(170, 120), &mut ink), None);
    assert_eq!(n.painted_on(IRect::from_size(200, 150), &mut ink), Some(IRect::new(150, 100, 190, 130)));
    let papered = Nested { paper: Some([255; 4]), ..n.clone() };
    assert_eq!(papered.painted_on(IRect::from_size(200, 150), &mut ink), None);
}
